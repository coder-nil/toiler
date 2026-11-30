//! 适配技能文件名的大小写，其余扫描与解析规则仍由 rpi 处理。

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use rpi_tools::env::{ExecutionEnv, FileContent, FileInfo, FileKind, FileSystem, Shell};
use rpi_tools::{ExecutionError, FileError, OsExecutionEnv, ShellExecOptions, ShellOutput};
use tokio_util::sync::CancellationToken;

pub(super) struct SkillEnvironment(OsExecutionEnv);

type Cancel<'a> = Option<&'a CancellationToken>;

impl SkillEnvironment {
    pub(super) fn new(cwd: &Path) -> Self {
        Self(OsExecutionEnv::with_cwd(cwd.to_path_buf()))
    }
}

macro_rules! impl_skill_filesystem {
    ($( $name:ident($($arg:ident: $ty:ty),*) -> $result:ty; )*) => {
        #[async_trait]
        impl FileSystem for SkillEnvironment {
            fn cwd(&self) -> &Path {
                self.0.cwd()
            }

            $(async fn $name(&self, $($arg: $ty),*) -> Result<$result, FileError> {
                self.0.$name($($arg),*).await
            })*

            async fn list_dir(&self, path: &str, cancel: Cancel<'_>) -> Result<Vec<FileInfo>, FileError> {
                let mut entries = self.0.list_dir(path, cancel).await?;
                // 只调整加载器比较的名称，保留真实路径供读取、忽略规则和诊断使用。
                // 大小写敏感文件系统上若有多个候选，优先使用标准拼写。
                if let Some(entry) = entries.iter_mut()
                    .filter(|entry| matches!(entry.kind, FileKind::File | FileKind::Symlink))
                    .filter(|entry| entry.name.eq_ignore_ascii_case("SKILL.md"))
                    .min_by(|a, b| (a.name != "SKILL.md", &a.name).cmp(&(b.name != "SKILL.md", &b.name)))
                {
                    if entry.name != "SKILL.md" {
                        entry.name = "SKILL.md".into();
                    }
                }
                Ok(entries)
            }

            async fn cleanup(&self) {
                FileSystem::cleanup(&self.0).await;
            }
        }
    };
}

impl_skill_filesystem! {
    absolute_path(path: &str, cancel: Cancel<'_>) -> PathBuf;
    join_path(parts: &[&str], cancel: Cancel<'_>) -> PathBuf;
    read_text_file(path: &str, cancel: Cancel<'_>) -> String;
    read_text_lines(path: &str, max_lines: Option<usize>, cancel: Cancel<'_>) -> Vec<String>;
    read_binary_file(path: &str, cancel: Cancel<'_>) -> Vec<u8>;
    write_file(path: &str, content: FileContent, cancel: Cancel<'_>) -> ();
    append_file(path: &str, content: FileContent, cancel: Cancel<'_>) -> ();
    rename_file(source: &str, dest: &str, cancel: Cancel<'_>) -> ();
    file_info(path: &str, cancel: Cancel<'_>) -> FileInfo;
    canonical_path(path: &str, cancel: Cancel<'_>) -> PathBuf;
    exists(path: &str, cancel: Cancel<'_>) -> bool;
    create_dir(path: &str, recursive: bool, cancel: Cancel<'_>) -> ();
    remove(path: &str, recursive: bool, force: bool, cancel: Cancel<'_>) -> ();
    create_temp_dir(prefix: Option<&str>, cancel: Cancel<'_>) -> PathBuf;
    create_temp_file(prefix: &str, suffix: &str, cancel: Cancel<'_>) -> PathBuf;
}

#[async_trait]
impl Shell for SkillEnvironment {
    async fn exec<'a>(
        &'a self,
        command: &str,
        options: ShellExecOptions<'a>,
    ) -> Result<ShellOutput, ExecutionError> {
        self.0.exec(command, options).await
    }

    async fn cleanup(&self) {
        Shell::cleanup(&self.0).await;
    }
}

impl ExecutionEnv for SkillEnvironment {}
