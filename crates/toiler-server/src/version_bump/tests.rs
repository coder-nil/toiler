//! 版本移植规则的回归用例。
//!
//! 重点是**与 `tools/bump-version.py` 语义一致**：桌面壳走 Rust，开发者 CLI 走
//! Python，两边算出的下一版本 / 变更记录分类必须相同，否则「界面上看到的预览」
//! 和「脚本算出来的」会不一致。

use super::*;

fn commit(hash: &str, subject: &str, details: &str) -> ReleaseCommit {
    ReleaseCommit {
        hash: hash.into(),
        subject: subject.into(),
        details: details.into(),
    }
}

// ---------------------------------------------------------------- semver

#[test]
fn parses_plain_and_prerelease_and_v_prefix() {
    let v = Semver::parse("1.2.3").unwrap();
    assert_eq!((v.major, v.minor, v.patch), (1, 2, 3));
    assert_eq!(v.pre, "");

    let v = Semver::parse("v1.0.4").unwrap();
    assert_eq!(v.render(), "1.0.4", "前导 v 要去掉");

    let v = Semver::parse("1.0.4-alpha.1").unwrap();
    assert_eq!(v.pre, "alpha.1");
    assert_eq!(v.render(), "1.0.4-alpha.1");
}

#[test]
fn rejects_malformed_versions() {
    for bad in ["1.2", "1.2.3.4", "abc", "", "1.2.x", "v", "1.2.3-"] {
        assert!(Semver::parse(bad).is_err(), "应拒绝：{bad}");
    }
}

/// 预发布转正是最容易搞错的一条：`1.2.3-beta.1` 的 patch 不是 `1.2.4`。
/// `tools/bump-version.py` 的 `next_version` 同样如此。
#[test]
fn patch_on_prerelease_promotes_instead_of_incrementing() {
    let current = Semver::parse("1.2.3-beta.1").unwrap();
    let (next, note) = next_version(&current, Level::Patch).unwrap();
    assert_eq!(next.render(), "1.2.3");
    assert!(note.contains("预发布转正"), "{note}");
}

#[test]
fn increments_match_python_rules() {
    let cases = [
        ("1.0.4", Level::Patch, "1.0.5"),
        ("1.0.4", Level::Minor, "1.1.0"),
        ("1.0.4", Level::Major, "2.0.0"),
        // minor/major 会清掉预发布后缀。
        ("1.2.3-beta.1", Level::Minor, "1.3.0"),
        ("1.2.3-beta.1", Level::Major, "2.0.0"),
        ("0.0.1", Level::Patch, "0.0.2"),
    ];
    for (current, level, want) in cases {
        let (next, _) = next_version(&Semver::parse(current).unwrap(), level).unwrap();
        assert_eq!(next.render(), want, "{current} + {level:?}");
    }
}

#[test]
fn version_increment_reports_overflow() {
    let current = Semver::parse("1.0.18446744073709551615").unwrap();
    assert!(next_version(&current, Level::Patch).is_err());
}

// ------------------------------------------------------- 提交分类

#[test]
fn classifies_conventional_commits() {
    assert_eq!(conventional_kind("feat(git): 加功能"), "feat");
    assert_eq!(conventional_kind("fix: 修"), "fix");
    assert_eq!(conventional_kind("feat!: 破坏性"), "feat");
    assert_eq!(conventional_kind("feat(scope)!: x"), "feat");
    assert_eq!(conventional_kind("chore: x"), "chore");
    // 无 conventional 前缀 / 合并提交 / scope 未闭合。
    assert_eq!(conventional_kind("Merge branch 'x'"), "");
    assert_eq!(conventional_kind("随便写的主题"), "");
    assert_eq!(conventional_kind("feat(broken: x"), "");
    assert_eq!(conventional_kind("FEAT: 大写不算"), "");
}

#[test]
fn sections_split_feat_fix_and_everything_else() {
    let commits = [
        commit("aaaaaaaaaaaabbbb", "feat(git): 加面板", "细节一；细节二"),
        commit("ccccccccccccdddd", "fix(server): 修崩溃", ""),
        commit("eeeeeeeeeeeeffff", "chore: 杂务", ""),
        commit("1111111111112222", "Merge branch 'x'", ""),
    ];
    let sections = changelog_sections(&commits, "1.0.5");

    let by_title = |name: &str| {
        sections
            .iter()
            .find(|s| s.title == name)
            .map(|s| s.items.clone())
            .unwrap_or_default()
    };

    let added = by_title("Added");
    assert_eq!(added.len(), 1);
    assert!(
        added[0].starts_with("feat(git): 加面板（`aaaaaaaaaaaa`）：细节一；细节二"),
        "{added:?}"
    );

    let fixed = by_title("Fixed");
    assert_eq!(fixed.len(), 1);
    assert_eq!(fixed[0], "fix(server): 修崩溃（`cccccccccccc`）");

    // chore 与合并没有 conventional 前缀 → Changed，且不能丢。
    let changed = by_title("Changed");
    assert_eq!(changed.len(), 3);
    assert!(changed.iter().any(|i| i.contains("chore: 杂务")));
    assert!(changed.iter().any(|i| i.contains("Merge branch")));
    // 末尾那条版本统一说明自动加。
    assert!(
        changed.last().unwrap().contains("统一为 `1.0.5`"),
        "{changed:?}"
    );
}

#[test]
fn sections_skip_empty_groups_and_keep_order() {
    let sections = changelog_sections(&[commit("aaaaaaaaaaaa", "fix: x", "")], "2.0.0");
    let titles: Vec<&str> = sections.iter().map(|s| s.title).collect();
    // Added 为空被跳过，但 Changed（版本统一说明）恒存在，Fixed 有内容。
    assert_eq!(titles, vec!["Changed", "Fixed"]);
    assert_eq!(sections[0].kind, "changed");
    assert_eq!(sections[1].kind, "fixed");
}

#[test]
fn no_commits_still_records_version_unification() {
    let sections = changelog_sections(&[], "1.0.8");
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].title, "Changed");
    assert!(sections[0].items[0].contains("统一为 `1.0.8`"));
}

// ------------------------------------------------------ Cargo.lock

const LOCK_SAMPLE: &str = r#"version = 3

[[package]]
name = "anyhow"
version = "1.0.86"

[[package]]
name = "toiler-server"
version = "1.0.7"
dependencies = ["axum"]

[[package]]
name = "toiler-session"
version = "1.0.7"

[[package]]
name = "toiler-desktop"
version = "1.0.7"

[[package]]
name = "toiler-poc"
version = "1.0.7"
"#;

#[test]
fn rewrites_only_local_crates_in_lock() {
    let out = rewrite_cargo_lock(LOCK_SAMPLE, "1.0.8").unwrap();
    assert!(
        out.contains("name = \"anyhow\"\nversion = \"1.0.86\""),
        "第三方包不能动"
    );
    assert!(out.contains("name = \"toiler-server\"\nversion = \"1.0.8\""));
    assert!(out.contains("name = \"toiler-session\"\nversion = \"1.0.8\""));
    assert!(out.contains("name = \"toiler-desktop\"\nversion = \"1.0.8\""));
    assert!(out.contains("name = \"toiler-poc\"\nversion = \"1.0.8\""));
    assert!(!out.contains("1.0.7"), "不该残留旧版本：\n{out}");
}

#[test]
fn lock_rewrite_rejects_missing_or_duplicated_crate() {
    // 缺一个本地包（每个都必须恰好 1 处）。
    let missing = LOCK_SAMPLE.replace(
        "[[package]]\nname = \"toiler-poc\"\nversion = \"1.0.7\"",
        "",
    );
    let err = rewrite_cargo_lock(&missing, "1.0.8").unwrap_err().0;
    assert!(err.contains("toiler-poc"), "{err}");

    // 同名包出现两次。
    let duplicate =
        format!("{LOCK_SAMPLE}\n[[package]]\nname = \"toiler-poc\"\nversion = \"1.0.7\"\n");
    let err = rewrite_cargo_lock(&duplicate, "1.0.8").unwrap_err().0;
    assert!(err.contains("2 处"), "{err}");
}

// ------------------------------------------------- 文本改写（不能重排）

/// `tauri.conf.json` 的 `capabilities` 是单行手写格式，JSON 往返会摊成多行。
/// 这里断言改写后**除 version 那一行外逐字节相同**。
#[test]
fn tauri_rewrite_touches_only_the_version_line() {
    let original = "{\n  \"productName\": \"Toiler\",\n  \"version\": \"1.0.7\",\n  \"bundle\": {\n    \"capabilities\": [\"core:default\", \"shell:allow-open\"]\n  }\n}\n";
    let out = rewrite_tauri_version(original, "1.0.8").unwrap();
    let expected = original.replace("\"version\": \"1.0.7\"", "\"version\": \"1.0.8\"");
    assert_eq!(out, expected);
    // 单行数组没有被摊开。
    assert!(out.contains("\"capabilities\": [\"core:default\", \"shell:allow-open\"]"));
}

#[test]
fn tauri_rewrite_requires_exactly_one_version_line() {
    let none = "{\n  \"productName\": \"x\"\n}\n";
    assert!(rewrite_tauri_version(none, "1.0.8").is_err());

    // 缩进更深的不算顶层（bundle.version 之类）。
    let nested =
        "{\n  \"version\": \"1.0.7\",\n  \"bundle\": {\n    \"version\": \"9.9.9\",\n  }\n}\n";
    let out = rewrite_tauri_version(nested, "1.0.8").unwrap();
    assert!(out.contains("  \"version\": \"1.0.8\""));
    assert!(out.contains("\"version\": \"9.9.9\""), "嵌套版本不能被改");
}

#[test]
fn cargo_toml_rewrite_anchors_on_package_name() {
    let original = "[package]\nname = \"toiler-server\"\nversion = \"1.0.7\"\nedition = \"2021\"\n\n[dependencies]\nanyhow = { version = \"1\" }\n";
    let out = rewrite_cargo_toml(original, "1.0.8").unwrap();
    assert!(out.contains("name = \"toiler-server\"\nversion = \"1.0.8\""));
    // 依赖里的 version 不能被误伤。
    assert!(out.contains("anyhow = { version = \"1\" }"));
}

#[test]
fn cargo_toml_without_matching_package_fails() {
    let other = "[package]\nname = \"unrelated\"\nversion = \"1.0.7\"\n";
    assert!(rewrite_cargo_toml(other, "1.0.8").is_err());
}

// ------------------------------------------------------------- 其他

#[test]
fn level_serializes_lowercase_for_the_wire() {
    assert_eq!(serde_json::to_string(&Level::Patch).unwrap(), "\"patch\"");
    assert_eq!(
        serde_json::from_str::<Level>("\"major\"").unwrap(),
        Level::Major
    );
    assert!(serde_json::from_str::<Level>("\"bogus\"").is_err());
}

#[test]
fn today_has_iso_shape() {
    let today = today_local();
    assert_eq!(today.len(), 10, "{today}");
    let (y, rest) = today.split_once('-').unwrap();
    assert_eq!(y.len(), 4);
    assert_eq!(rest.len(), 5);
}

#[test]
fn json_dump_matches_repo_formatting() {
    // 两份 package 文件都是 2 空格缩进 + 末尾换行；不一致会产生无关 diff。
    let text = dump_json(&json!({"version": "1.0.8", "nested": {"a": 1}}));
    assert!(text.contains("  \"version\": \"1.0.8\""));
    assert!(text.ends_with("}\n"));
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        let path = root.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

#[test]
fn npm_preview_and_confirm_include_existing_changelog() {
    let manifest = "{\r\n  \"dependencies\": {\"version\": \"1.2.3\"},\r\n  \"version\": \"1.2.3\", \"name\": \"demo\"\r\n}\r\n";
    let lock = r#"{"version":"1.2.3","packages":{"":{"version":"1.2.3"},"node_modules/version":{"version":"1.2.3"}}}"#;
    let changelog =
        "# 更新记录\r\n\r\n## [Unreleased]\r\n\r\n## [v1.2.3] - 2025-01-01\r\n\r\n- 旧版本记录\r\n";
    let root = project(&[
        ("package.json", manifest),
        ("package-lock.json", lock),
        ("Changelog.md", changelog),
    ]);
    let root = root.path();
    git(root, &["init"]).unwrap();
    git(root, &["config", "user.name", "Toiler Test"]).unwrap();
    git(root, &["config", "user.email", "test@example.invalid"]).unwrap();
    git(root, &["config", "core.autocrlf", "false"]).unwrap();
    git(root, &["config", "core.hooksPath", ".git/no-hooks"]).unwrap();
    git(
        root,
        &[
            "add",
            "--",
            "package.json",
            "package-lock.json",
            "Changelog.md",
        ],
    )
    .unwrap();
    git(
        root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "feat: 初始提交",
        ],
    )
    .unwrap();
    let mut req = UpgradeRequest {
        level: Level::Patch,
        dry_run: true,
        expected_head: None,
        expected_version: None,
        expected_plan: None,
        use_model: false,
    };
    let preview = upgrade(root, &req).unwrap();
    assert_eq!(
        preview["files"],
        json!(["package.json", "package-lock.json", "Changelog.md"])
    );
    assert_eq!(preview["current"], "1.2.3");
    assert_eq!(preview["version"], "1.2.4");
    let notes = preview["output"].as_str().unwrap();
    assert!(notes.contains("feat: 初始提交"));
    assert_eq!(
        std::fs::read_to_string(root.join("Changelog.md")).unwrap(),
        changelog
    );
    assert_eq!(
        std::fs::read_to_string(root.join("package.json")).unwrap(),
        manifest
    );
    assert!(git(root, &["status", "--porcelain"]).unwrap().is_empty());
    assert!(git(root, &["tag", "--list"]).unwrap().is_empty());
    req.dry_run = false;
    req.expected_head = preview["head"].as_str().map(str::to_owned);
    req.expected_version = preview["version"].as_str().map(str::to_owned);
    assert!(upgrade(root, &req).unwrap_err().0.contains("重新预览"));
    req.expected_plan = preview["planId"].as_str().map(str::to_owned);
    let result = upgrade(root, &req).unwrap();
    assert_eq!(
        git(root, &["rev-parse", "refs/tags/v1.2.4"]).unwrap(),
        result["commit"].as_str().unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(root.join("package.json")).unwrap(),
        manifest.replace(
            "\"version\": \"1.2.3\", \"name\"",
            "\"version\": \"1.2.4\", \"name\""
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.join("package-lock.json")).unwrap(),
        lock.replacen("1.2.3", "1.2.4", 2)
    );
    let block = notes
        .replacen("## [1.2.4]", "## [v1.2.4]", 1)
        .replace('\n', "\r\n");
    let expected = changelog.replacen("## [v1.2.3]", &format!("{block}## [v1.2.3]"), 1);
    assert_eq!(
        std::fs::read_to_string(root.join("Changelog.md")).unwrap(),
        expected
    );
    assert_eq!(
        git(root, &["show", "refs/tags/v1.2.4:Changelog.md"]).unwrap(),
        expected.trim_end()
    );
    assert!(git(root, &["status", "--porcelain"]).unwrap().is_empty());
}

#[test]
fn changelog_without_release_headings_keeps_existing_text() {
    let root = project(&[
        ("VERSION", "1.2.3\n"),
        (CHANGELOG_MD, "# 变更记录\n\n旧记录"),
    ]);
    let result = plan(root.path(), Level::Patch, &[]).unwrap();
    assert_eq!(result.files, ["VERSION", CHANGELOG_MD]);
    assert_eq!(
        result.edits[1].content,
        format!("# 变更记录\n\n旧记录\n\n{}", result.changelog_md)
    );
}

#[test]
fn changelog_with_target_version_stops_upgrade() {
    for heading in ["## [1.2.4] - 2025-01-01", "## v1.2.4 (2025-01-01)"] {
        let root = project(&[("VERSION", "1.2.3\n"), (CHANGELOG_MD, heading)]);
        let error = plan(root.path(), Level::Patch, &[]).unwrap_err().0;
        assert!(error.contains("已包含版本 1.2.4"), "{error}");
    }
}

#[test]
fn cargo_preview_updates_only_local_root_package() {
    let manifest =
        "[package]\nversion = '1.2.3' # 发布版本\nname = 'demo'\n\n[dependencies]\nlib = '1.2.3'\n";
    let lock = "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\ndependencies = [\"lib\"]\n\n[[package]]\nname = \"lib\"\nversion = \"1.2.3\"\n";
    let root = project(&[("Cargo.toml", manifest), ("Cargo.lock", lock)]);
    let result = plan(root.path(), Level::Minor, &[]).unwrap();
    assert_eq!(result.files, ["Cargo.toml", "Cargo.lock"]);
    assert_eq!(
        result.edits[0].content,
        manifest.replace("'1.2.3' #", "\"1.3.0\" #")
    );
    assert_eq!(result.edits[1].content, lock.replacen("1.2.3", "1.3.0", 1));
}

#[test]
fn recognizes_python_tauri_and_plain_version_files() {
    for (path, old, new) in [
        (
            "pyproject.toml",
            "[project]\nversion = \"2.1.0\"\n",
            "[project]\nversion = \"3.0.0\"\n",
        ),
        (
            "pyproject.toml",
            "[tool.poetry]\nversion = \"2.1.0\"\n",
            "[tool.poetry]\nversion = \"3.0.0\"\n",
        ),
        (
            "src-tauri/tauri.conf.json",
            r#"{"version":"2.1.0","bundle":{"version":"2.1.0"}}"#,
            r#"{"version":"3.0.0","bundle":{"version":"2.1.0"}}"#,
        ),
        ("VERSION", "v2.1.0\r\n", "v3.0.0\r\n"),
    ] {
        let root = project(&[(path, old)]);
        let result = plan(root.path(), Level::Major, &[]).unwrap();
        assert_eq!(result.files, [path]);
        assert_eq!(result.edits[0].content, new);
    }
}

#[test]
fn reports_unknown_ambiguous_or_out_of_sync_sources() {
    let root = project(&[("package.json", "{}")]);
    assert!(plan(root.path(), Level::Patch, &[])
        .unwrap_err()
        .0
        .contains("未找到"));
    let root = project(&[
        ("package.json", r#"{"version":"1.0.0"}"#),
        ("VERSION", "1.0.0\n"),
    ]);
    let error = plan(root.path(), Level::Patch, &[]).unwrap_err().0;
    assert!(
        error.contains("多个版本来源")
            && error.contains("package.json")
            && error.contains("VERSION")
    );
    let root = project(&[
        ("package.json", r#"{"version":"1.0.0"}"#),
        ("package-lock.json", r#"{"version":"2.0.0"}"#),
    ]);
    assert!(plan(root.path(), Level::Patch, &[])
        .unwrap_err()
        .0
        .contains("不一致"));
}

#[test]
fn toiler_release_still_updates_all_version_and_changelog_files() {
    let root = project(&[
        (TAURI_CONF, "{\n  \"identifier\": \"com.toiler.desktop\",\n  \"version\": \"1.0.7\",\n  \"bundle\": {}\n}\n"),
        (PACKAGE_JSON, r#"{"version":"1.0.7"}"#),
        (PACKAGE_LOCK, r#"{"version":"1.0.7","packages":{"":{"version":"1.0.7"}}}"#),
        (CHANGELOG_MD, "# Changelog\n\n## [1.0.7]\n"),
        (CHANGELOG_JSON, "[]\n"),
        (CARGO_LOCK, LOCK_SAMPLE),
    ]);
    for (rel, name) in CARGO_TOMLS.into_iter().zip([
        "toiler-poc",
        "toiler-session",
        "toiler-server",
        "toiler-desktop",
    ]) {
        let path = root.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.7\"\n"),
        )
        .unwrap();
    }
    let result = plan(root.path(), Level::Patch, &[]).unwrap();
    assert_eq!(result.version, "1.0.8");
    assert_eq!(result.files.len(), 10);
    assert!(result.edits.iter().all(|e| e.content.contains("1.0.8")));
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_version_sources() {
    let outside = project(&[("VERSION", "1.2.3\n")]);
    let root = project(&[]);
    std::os::unix::fs::symlink(outside.path().join("VERSION"), root.path().join("VERSION"))
        .unwrap();
    assert!(plan(root.path(), Level::Patch, &[])
        .unwrap_err()
        .0
        .contains("符号链接"));
}
