//! Both Windows distributions share the same runtime file set.
//! Never extract archive paths. Only write the names defined here.
use anyhow::{ensure, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::Path,
};
use tempfile::TempDir;

const FILES: [&str; 10] = [
    "frontend/index.html",
    "frontend/i18n.js",
    "frontend/meow.js",
    "frontend/meow.css",
    "frontend/tauri-bridge.js",
    "LICENSE.meow.txt",
    "LICENSE.wintun.txt",
    "wintun.dll",
    "meow.exe",
    "clash-meow.exe",
];
const MAX_EXPANDED: u64 = 256 * 1024 * 1024;
pub(super) const PREFIX: &str = ".meow-update-";

pub(super) struct Stage {
    pub dir: TempDir,
    hashes: Vec<[u8; 32]>,
}

fn check_dir(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_dir(), "expected a directory");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "unexpected reparse point"
        );
    }
    Ok(())
}

fn hash(path: &Path) -> Result<[u8; 32]> {
    ensure!(fs::symlink_metadata(path)?.is_file());
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().into())
}

pub(super) fn unpack(root: &Path, input: impl Read + Seek) -> Result<Stage> {
    let mut archive = zip::ZipArchive::new(input)?;
    ensure!((FILES.len()..=FILES.len() + 2).contains(&archive.len()));
    let dir = tempfile::Builder::new().prefix(PREFIX).tempdir_in(root)?;
    fs::create_dir(dir.path().join("frontend"))?;
    let mut left = MAX_EXPANDED;
    let mut names = std::collections::HashSet::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name()?.into_owned();
        ensure!(entry.is_file() && names.insert(name.clone()));
        if matches!(name.as_str(), "config.yaml" | "README.md") {
            continue;
        }
        let fixed = FILES
            .iter()
            .find(|n| **n == name)
            .ok_or_else(|| anyhow::anyhow!("unexpected file"))?;
        let size = entry.size();
        ensure!(size > 0 && size <= left);
        let path = dir.path().join(fixed);
        let mut file = File::create_new(&path)?;
        ensure!(io::copy(&mut entry.take(size + 1), &mut file)? == size);
        file.sync_all()?;
        left -= size;
        if name.ends_with(".exe") || name.ends_with(".dll") {
            let mut header = [0u8; 2];
            File::open(&path)?.read_exact(&mut header)?;
            ensure!(&header == b"MZ");
        }
    }
    let hashes = FILES
        .iter()
        .map(|name| hash(&dir.path().join(name)))
        .collect::<Result<_>>()?;
    Ok(Stage { dir, hashes })
}

impl Stage {
    pub fn verify(&self, root: &Path) -> Result<()> {
        check_dir(self.dir.path())?;
        check_dir(&self.dir.path().join("frontend"))?;
        check_dir(&root.join("frontend"))?;
        for (name, expected) in FILES.iter().zip(&self.hashes) {
            ensure!(hash(&self.dir.path().join(name))? == *expected);
            let dst = root.join(name);
            if dst.try_exists()? {
                ensure!(fs::symlink_metadata(dst)?.is_file());
            }
        }
        Ok(())
    }

    // Replace the running manager last. On Windows its image can be renamed
    // on the same volume, and is released when the old process exits.
    pub fn replace(self, root: &Path, launch: impl FnOnce() -> Result<()>) -> Result<()> {
        self.verify(root)?;
        let backup = self.dir.path().join("old");
        fs::create_dir_all(backup.join("frontend"))?;
        let mut moves = Vec::new();
        let attempt = (|| {
            for name in FILES {
                let dst = root.join(name);
                let old = backup.join(name);
                let had_old = dst.try_exists()?;
                if had_old {
                    fs::rename(&dst, &old)?;
                }
                moves.push((dst.clone(), old, had_old, false));
                fs::rename(self.dir.path().join(name), &dst)?;
                moves.last_mut().unwrap().3 = true;
            }
            launch()
        })();
        if attempt.is_err() {
            let mut complete = true;
            for (dst, old, had_old, installed) in moves.into_iter().rev() {
                if installed && fs::remove_file(&dst).is_err() {
                    complete = false;
                }
                if had_old && fs::rename(&old, &dst).is_err() {
                    complete = false;
                }
            }
            if !complete {
                let _ = self.dir.keep();
                anyhow::bail!("rollback incomplete; backups retained");
            }
        }
        attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    fn fixture(extra: &str) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in FILES.iter().copied().chain([extra]) {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"MZ version 2").unwrap();
        }
        zip.finish().unwrap()
    }
    fn populated() -> TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("frontend")).unwrap();
        fs::create_dir(root.path().join("data")).unwrap();
        for name in FILES
            .iter()
            .copied()
            .chain(["config.yaml", "data/profiles.json"])
        {
            fs::write(root.path().join(name), b"original").unwrap();
        }
        root
    }
    #[test]
    #[ignore = "Requires a local release ZIP built by package-windows.ps1"]
    fn apply_local_release_to_isolated_directory() {
        let name = format!("Clash-Meow-{}-windows-x64.zip", super::super::CURRENT);
        let root = populated();
        let stage = unpack(root.path(), File::open(name).unwrap()).unwrap();
        let expected = stage.hashes.clone();
        stage.replace(root.path(), || Ok(())).unwrap();
        for (name, digest) in FILES.iter().zip(expected) {
            assert_eq!(hash(&root.path().join(name)).unwrap(), digest);
        }
        for name in ["config.yaml", "data/profiles.json"] {
            assert_eq!(fs::read(root.path().join(name)).unwrap(), b"original");
        }
    }

    #[test]
    fn confines_paths_and_restores_every_file_after_failure() {
        let root = populated();
        let base = root.path();
        assert!(unpack(base, fixture("../outside")).is_err());
        assert!(unpack(base, fixture("data/profiles.json")).is_err());
        let stage = unpack(base, fixture("config.yaml")).unwrap();
        fs::write(stage.dir.path().join("frontend/meow.js"), b"changed").unwrap();
        assert!(stage
            .replace(base, || panic!("changed file was accepted"))
            .is_err());
        let stage = unpack(base, fixture("config.yaml")).unwrap();
        assert!(stage
            .replace(base, || anyhow::bail!("simulated launch failure"))
            .is_err());
        for name in FILES {
            assert_eq!(fs::read(base.join(name)).unwrap(), b"original");
        }
        let stage = unpack(base, fixture("config.yaml")).unwrap();
        stage.replace(base, || Ok(())).unwrap();
        for name in FILES {
            assert_eq!(fs::read(base.join(name)).unwrap(), b"MZ version 2");
        }
        for name in ["config.yaml", "data/profiles.json"] {
            assert_eq!(fs::read(base.join(name)).unwrap(), b"original");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_replaces_running_image_in_sandbox() {
        use std::{os::windows::process::CommandExt, process::Command};
        let exe = std::env::current_exe().unwrap();
        const KEY: &str = "MEOW_TEST_RUNNING_IMAGE";
        if let Some(path) = std::env::var_os(KEY) {
            let base = exe.parent().unwrap();
            assert_eq!(base, Path::new(&path));
            assert_eq!(exe.file_name().unwrap(), "clash-meow.exe");
            assert!(base
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("meow-image-test-"));
            assert_eq!(
                fs::read(base.join("data/profiles.json")).unwrap(),
                b"original"
            );
            let mut stage = unpack(base, fixture("config.yaml")).unwrap();
            let manager = stage.dir.path().join("clash-meow.exe");
            fs::copy(&exe, &manager).unwrap();
            *stage.hashes.last_mut().unwrap() = hash(&manager).unwrap();
            stage
                .replace(base, || {
                    let result = Command::new(&exe)
                        .args(["--list", "--exact", "no_such_test"])
                        .env_remove(KEY)
                        .creation_flags(0x08000000)
                        .output()?;
                    ensure!(result.status.success());
                    Ok(())
                })
                .unwrap();
            return;
        }
        let root = tempfile::Builder::new()
            .prefix("meow-image-test-")
            .tempdir()
            .unwrap();
        let base = root.path();
        fs::create_dir(base.join("frontend")).unwrap();
        fs::create_dir(base.join("data")).unwrap();
        fs::write(base.join("data/profiles.json"), b"original").unwrap();
        fs::write(base.join("config.yaml"), b"original").unwrap();
        let test_exe = base.join("clash-meow.exe");
        fs::copy(&exe, &test_exe).unwrap();
        let result = Command::new(test_exe)
            .args(["windows_replaces_running_image_in_sandbox", "--nocapture"])
            .env(KEY, base)
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fs::read(base.join("meow.exe")).unwrap(), b"MZ version 2");
        assert_eq!(fs::read(base.join("config.yaml")).unwrap(), b"original");
    }
}
