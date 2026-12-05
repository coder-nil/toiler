//! 常见项目的版本来源。只读取约定位置，不扫描源码猜版本，也不运行项目脚本。

use std::{collections::HashMap, io::ErrorKind};

use serde_json::value::RawValue;
use toml_edit::{Document, Item, TableLike};

use super::*;

pub(super) fn check_file(root: &Path, rel: &str) -> Result<bool> {
    let path = root.join(rel);
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return fail(format!("无法检查 {rel}：{e}")),
    };
    let real = path
        .canonicalize()
        .map_err(|e| BumpError(format!("无法解析 {rel}：{e}")))?;
    if !metadata.is_file() || real != path {
        return fail(format!(
            "版本文件必须是仓库内的普通文件，不能经过符号链接：{rel}"
        ));
    }
    Ok(true)
}

pub(super) fn read_optional(root: &Path, rel: &str) -> Result<Option<String>> {
    if !check_file(root, rel)? {
        return Ok(None);
    }
    std::fs::read_to_string(root.join(rel))
        .map(Some)
        .map_err(|e| BumpError(format!("读取 {rel} 失败：{e}")))
}

pub(super) fn is_toiler(root: &Path) -> Result<bool> {
    let Some(text) = read_optional(root, TAURI_CONF)? else {
        return Ok(false);
    };
    Ok(serde_json::from_str::<Value>(&text).is_ok_and(|value| {
        value.get("identifier").and_then(Value::as_str) == Some("com.toiler.desktop")
    }))
}

const CARGO: &str = "Cargo.toml";
const PYPROJECT: &str = "pyproject.toml";
const NPM: &str = "package.json";
const NPM_LOCK: &str = "package-lock.json";
const NPM_SHRINKWRAP: &str = "npm-shrinkwrap.json";

struct Source {
    rel: &'static str,
    text: String,
    current: String,
}

fn table<'a>(parent: &'a dyn TableLike, name: &str) -> Option<&'a dyn TableLike> {
    parent.get(name)?.as_table_like()
}

fn table_mut<'a>(parent: &'a mut dyn TableLike, name: &str) -> Option<&'a mut dyn TableLike> {
    parent.get_mut(name)?.as_table_like_mut()
}

fn toml(text: &str, rel: &str) -> Result<Document> {
    text.parse()
        .map_err(|e| BumpError(format!("{rel} 不是合法 TOML：{e}")))
}

fn json_object<'a>(text: &'a str, rel: &str) -> Result<HashMap<String, &'a RawValue>> {
    serde_json::from_str(text).map_err(|e| BumpError(format!("{rel} 不是合法 JSON 对象：{e}")))
}

fn json_string(raw: &RawValue, rel: &str) -> Result<String> {
    serde_json::from_str::<String>(raw.get())
        .map_err(|_| BumpError(format!("{rel} 的版本字段必须是字符串")))
}

fn python_table(doc: &Document) -> Option<&dyn TableLike> {
    table(doc.as_table(), "project").or_else(|| table(table(doc.as_table(), "tool")?, "poetry"))
}

fn source(root: &Path, rel: &'static str) -> Result<Option<Source>> {
    let Some(text) = read_optional(root, rel)? else {
        return Ok(None);
    };
    let current = match rel {
        CARGO | PYPROJECT => {
            let doc = toml(&text, rel)?;
            let section = if rel == CARGO {
                table(doc.as_table(), "package")
            } else {
                python_table(&doc)
            };
            section
                .and_then(|section| section.get("version"))
                .map(|v| {
                    v.as_str().map(str::to_owned).ok_or_else(|| {
                        BumpError(format!("{rel} 的版本不是静态字符串，无法自动升级"))
                    })
                })
                .transpose()?
        }
        "VERSION" | "VERSION.txt" => Some(text.trim().to_owned()),
        _ => json_object(&text, rel)?
            .get("version")
            .map(|raw| json_string(raw, rel))
            .transpose()?,
    };
    Ok(current.map(|current| Source { rel, text, current }))
}

fn edit(root: &Path, rel: &str, content: String) -> PlannedEdit {
    PlannedEdit {
        path: root.join(rel),
        rel: rel.into(),
        content,
    }
}

// 使用原始 JSON 值的借用区间，避免把整个项目清单或大型锁文件重新排版。
fn rewrite_json(text: &str, fields: &[&RawValue], new: &str) -> String {
    let mut ranges: Vec<_> = fields
        .iter()
        .map(|raw| {
            let value = raw.get();
            let start = value.as_ptr() as usize - text.as_ptr() as usize;
            start..start + value.len()
        })
        .collect();
    ranges.sort_unstable_by_key(|range| range.start);
    let mut out = text.to_owned();
    let replacement = format!("\"{new}\"");
    for range in ranges.into_iter().rev() {
        out.replace_range(range, &replacement);
    }
    out
}

fn rewrite_toml_version(item: &mut Item, new: &str) {
    let old = item.as_value().expect("已确认版本字段为字符串");
    let mut replacement = toml_edit::Value::from(new);
    *replacement.decor_mut() = old.decor().clone();
    *item = Item::Value(replacement);
}

fn npm_lock(root: &Path, rel: &str, current: &str, new: &str) -> Result<Option<PlannedEdit>> {
    let Some(text) = read_optional(root, rel)? else {
        return Ok(None);
    };
    let lock = json_object(&text, rel)?;
    let mut versions = Vec::new();
    versions.extend(lock.get("version").copied());
    if let Some(packages) = lock.get("packages") {
        let packages = json_object(packages.get(), rel)?;
        if let Some(project) = packages.get("") {
            versions.extend(json_object(project.get(), rel)?.get("version").copied());
        }
    }
    for raw in &versions {
        if json_string(raw, rel)? != current {
            return fail(format!("{rel} 的根包版本与 {NPM} 不一致，请先同步后再升级"));
        }
    }
    Ok((!versions.is_empty()).then(|| edit(root, rel, rewrite_json(&text, &versions, new))))
}

fn cargo_lock(root: &Path, name: &str, current: &str, new: &str) -> Result<Option<PlannedEdit>> {
    let Some(text) = read_optional(root, CARGO_LOCK)? else {
        return Ok(None);
    };
    let mut doc = toml(&text, CARGO_LOCK)?;
    let packages = doc
        .get_mut("package")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or_else(|| BumpError(format!("{CARGO_LOCK} 缺少包清单")))?;
    let mut matches = packages
        .iter_mut()
        .filter(|pkg| pkg.get("name").and_then(Item::as_str) == Some(name));
    let package = matches
        .next()
        .ok_or_else(|| BumpError(format!("{CARGO_LOCK} 找不到根包 {name}")))?;
    // 同名多版本时，锁文件里的依赖字符串可能也带版本，不能只改包条目。
    if matches.next().is_some() || package.contains_key("source") {
        return fail(format!("{CARGO_LOCK} 无法唯一识别本地根包 {name}"));
    }
    let version = package
        .get_mut("version")
        .filter(|v| v.as_str() == Some(current))
        .ok_or_else(|| {
            BumpError(format!(
                "{CARGO_LOCK} 的根包版本与 {CARGO} 不一致，请先同步后再升级"
            ))
        })?;
    rewrite_toml_version(version, new);
    drop(matches);
    Ok(Some(edit(root, CARGO_LOCK, doc.to_string())))
}

fn changelog_edit(root: &Path, new: &str, block: &str) -> Result<Option<PlannedEdit>> {
    // 从目录项取实际拼写，避免在大小写不敏感的文件系统上重复匹配同一文件。
    let listing =
        std::fs::read_dir(root).map_err(|e| BumpError(format!("无法查找项目变更记录：{e}")))?;
    let mut names = Vec::new();
    for entry in listing {
        let name = entry
            .map_err(|e| BumpError(format!("无法读取仓库目录项：{e}")))?
            .file_name();
        if let Some(name) = name
            .to_str()
            .filter(|n| n.eq_ignore_ascii_case(CHANGELOG_MD))
        {
            names.push(name.to_owned());
        }
    }
    let rel = match names.as_slice() {
        [] => return Ok(None),
        [name] => name,
        _ => return fail("仓库根目录有多个同名的 Markdown 变更记录，无法确定要更新哪一个"),
    };
    let text = read_optional(root, rel)?
        .ok_or_else(|| BumpError(format!("变更记录 {rel} 已不存在，请重新预览")))?;
    let mut first = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(title) = line.strip_prefix("## ") {
            let title = title.trim_start();
            let bracketed = title.starts_with('[');
            let version = if bracketed {
                title[1..].split_once(']').map(|(version, _)| version)
            } else {
                title.split_whitespace().next()
            };
            if let Some((raw, version)) =
                version.and_then(|raw| Semver::parse(raw).ok().map(|v| (raw, v)))
            {
                if version.render() == new {
                    return fail(format!("{rel} 已包含版本 {new} 的变更记录，未修改任何文件"));
                }
                first.get_or_insert((offset, bracketed, raw.starts_with('v')));
            }
        }
        offset += line.len();
    }
    // 插在首个已有版本前，保留简介及 Unreleased；无版本标题时保留全文并在文末新增。
    let (anchor, bracketed, prefixed) = first.unwrap_or((text.len(), true, false));
    let prefix = if prefixed { "v" } else { "" };
    let heading = if bracketed {
        format!("[{prefix}{new}]")
    } else {
        format!("{prefix}{new}")
    };
    let block = block.replacen(&format!("## [{new}]"), &format!("## {heading}"), 1);
    let newline = if text
        .lines()
        .next()
        .is_some_and(|first| text[first.len()..].starts_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let mut content = text[..anchor].to_owned();
    if first.is_none() && !content.is_empty() {
        if !content.ends_with(newline) {
            content.push_str(newline);
        }
        if !content.ends_with(&format!("{newline}{newline}")) {
            content.push_str(newline);
        }
    }
    content.push_str(&block.replace('\n', newline));
    content.push_str(&text[anchor..]);
    Ok(Some(edit(root, rel, content)))
}

pub(super) fn plan(root: &Path, level: Level, commits: &[ReleaseCommit]) -> Result<Plan> {
    let mut sources = Vec::new();
    for rel in [
        NPM,
        CARGO,
        PYPROJECT,
        "tauri.conf.json",
        "src-tauri/tauri.conf.json",
        "VERSION",
        "VERSION.txt",
    ] {
        sources.extend(source(root, rel)?);
    }
    let source = match sources.as_slice() {
        [source] => source,
        [] => return fail("未找到可升级的静态项目版本。支持 package.json、Cargo.toml、pyproject.toml、tauri.conf.json 和 VERSION 文件；动态版本或其他布局请使用项目自己的发布工具。"),
        _ => {
            let files = sources.iter().map(|source| source.rel).collect::<Vec<_>>().join("、");
            return fail(format!("发现多个版本来源（{files}），无法确定项目发布规则，未修改任何文件"));
        }
    };
    let current =
        Semver::parse(&source.current).map_err(|e| BumpError(format!("{}：{e}", source.rel)))?;
    let (next, _) = next_version(&current, level)?;
    let new = next.render();
    let mut edits = Vec::new();
    let content = match source.rel {
        CARGO | PYPROJECT => {
            let mut doc = toml(&source.text, source.rel)?;
            let section = if source.rel == CARGO {
                if doc
                    .get("workspace")
                    .and_then(Item::as_table_like)
                    .and_then(|w| w.get("members"))
                    .is_some()
                {
                    return fail(
                        "Cargo 工作区可能有独立版本或内部依赖，请使用该工作区自己的发布工具",
                    );
                }
                let package = table_mut(doc.as_table_mut(), "package").expect("已找到根包");
                let name = package
                    .get("name")
                    .and_then(Item::as_str)
                    .ok_or_else(|| BumpError(format!("{CARGO} 缺少根包名称")))?;
                edits.extend(cargo_lock(root, name, &source.current, &new)?);
                package
            } else if doc.contains_key("project") {
                table_mut(doc.as_table_mut(), "project").expect("已找到项目表")
            } else {
                table_mut(doc.as_table_mut(), "tool")
                    .and_then(|tool| table_mut(tool, "poetry"))
                    .expect("已找到 Poetry 项目表")
            };
            rewrite_toml_version(section.get_mut("version").expect("已找到版本字段"), &new);
            doc.to_string()
        }
        "VERSION" | "VERSION.txt" => {
            let start = source.text.len() - source.text.trim_start().len();
            let end = start + source.current.len();
            let prefix = if source.current.starts_with('v') {
                "v"
            } else {
                ""
            };
            format!(
                "{}{prefix}{new}{}",
                &source.text[..start],
                &source.text[end..]
            )
        }
        _ => {
            let fields = json_object(&source.text, source.rel)?;
            if source.rel == NPM {
                if fields.contains_key("workspaces") {
                    return fail(
                        "npm 工作区可能有独立版本或内部依赖，请使用该工作区自己的发布工具",
                    );
                }
                for rel in [NPM_LOCK, NPM_SHRINKWRAP] {
                    edits.extend(npm_lock(root, rel, &source.current, &new)?);
                }
            }
            rewrite_json(&source.text, &[fields["version"]], &new)
        }
    };
    edits.insert(0, edit(root, source.rel, content));
    let sections = release_sections(commits, format!("项目版本号升级至 `{new}`。"));
    let block = changelog_block(&new, &today_local(), &sections);
    edits.extend(changelog_edit(root, &new, &block)?);
    Ok(build_plan(current, new, edits, sections, block))
}
