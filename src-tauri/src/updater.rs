use crate::{
    model::{Result, err},
    state::Shared,
    worker,
};
use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::Duration,
};
use tauri::{
    AppHandle, Manager,
    ipc::Channel,
    utils::{config::BundleType, platform::bundle_type},
};
use uuid::Uuid;

const API: &str = "https://api.github.com/repos/eevaal/rustbox/releases/latest";
const RELEASES: &str = "https://github.com/eevaal/rustbox/releases/download";
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;
const MAX_EXPANDED: u64 = 400 * 1024 * 1024;
const FILES: &[&str] = &[
    "sing-box.exe",
    "RustBox-LICENSE.txt",
    "sing-box-LICENSE.txt",
    "GPL-3.0.txt",
    "SOURCES.txt",
    "rustbox.exe",
];

// An offline URL Test can own a second sing-box.exe not tracked by Core.
pub static ENGINE_USE: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

impl Release {
    fn newer(&self, current: &Version) -> Result<Option<Version>> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let version = Version::parse(
            self.tag_name
                .strip_prefix('v')
                .ok_or("Неизвестный формат версии GitHub")?,
        )
        .map_err(err)?;
        if !version.pre.is_empty() || !version.build.is_empty() || &version <= current {
            return Ok(None);
        }
        Ok(Some(version))
    }

    fn asset(&self, version: &Version, installed: bool) -> Result<&Asset> {
        let suffix = if installed {
            "setup.exe"
        } else {
            "portable.zip"
        };
        let name = format!("RustBox_{version}_x64-{suffix}");
        self.assets
            .iter()
            .find(|a| a.name == name && (1..=MAX_DOWNLOAD).contains(&a.size))
            .ok_or_else(|| format!("В релизе нет подходящего файла {name}"))
    }
}

fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .user_agent(concat!("RustBox/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(err)
}

fn latest(client: &Client) -> Result<Release> {
    let response = client
        .get(API)
        .timeout(Duration::from_secs(30))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| {
            format!(
                "Не удалось проверить обновления на GitHub. {}",
                e.without_url()
            )
        })?;
    serde_json::from_reader(response.take(2 * 1024 * 1024)).map_err(err)
}

fn verified_copy(
    mut src: impl Read,
    mut dst: impl Write,
    asset: &Asset,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("GitHub не предоставил SHA-256 файла")?;
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut last = 0;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = src.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > asset.size {
            return Err("Превышен размер обновления".into());
        }
        hash.update(&buffer[..n]);
        dst.write_all(&buffer[..n]).map_err(err)?;
        let percent = bytes * 100 / asset.size;
        if percent != last {
            progress(percent);
            last = percent
        }
    }
    if bytes != asset.size || !hex::encode(hash.finalize()).eq_ignore_ascii_case(digest) {
        return Err("Проверка размера или SHA-256 обновления не пройдена".into());
    }
    dst.flush().map_err(err)
}

fn download(
    client: &Client,
    version: &Version,
    asset: &Asset,
    path: &Path,
    progress: impl FnMut(u64),
) -> Result<()> {
    let response = client
        .get(format!("{RELEASES}/v{version}/{}", asset.name))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось скачать обновление. {}", e.without_url()))?;
    let file = File::create_new(path).map_err(err)?;
    verified_copy(response, &file, asset, progress)?;
    file.sync_all().map_err(err)
}

fn unpack(path: &Path, stage: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(path).map_err(err)?).map_err(err)?;
    let mut remaining = MAX_EXPANDED;
    // Extract only the known flat package files. Never use an archive path as a destination.
    for name in FILES {
        let entry = archive
            .by_name(name)
            .map_err(|_| format!("В архиве нет файла {name}"))?;
        let size = entry.size();
        if !entry.is_file() || entry.is_symlink() || size == 0 || size > remaining {
            return Err(format!("Неверный файл обновления {name}"));
        }
        let mut output = File::create_new(stage.join(name)).map_err(err)?;
        if io::copy(&mut entry.take(size + 1), &mut output).map_err(err)? != size {
            return Err(format!("Файл {name} повреждён"));
        }
        remaining -= size;
    }
    Ok(())
}

fn old_binary(dir: &Path, id: Uuid) -> PathBuf {
    dir.join(format!(".rustbox-{id}.old"))
}

fn restart_command(exe: &Path, id: Uuid) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(exe.parent().expect("absolute application path"))
        .env("RUSTBOX_RESTART", format!("{}:{id}", std::process::id()));
    cmd
}

fn swap_portable(
    dir: &Path,
    stage: &Path,
    start: impl FnOnce(Uuid) -> io::Result<()>,
) -> Result<()> {
    let id = Uuid::new_v4();
    let backup = dir.join(format!(".rustbox-backup-{id}"));
    fs::create_dir(&backup).map_err(err)?;
    let mut moves = Vec::new();
    let result = (|| -> io::Result<()> {
        for &name in FILES {
            let dest = dir.join(name);
            let old = if name == "rustbox.exe" {
                old_binary(dir, id)
            } else {
                backup.join(name)
            };
            if dest.try_exists()? {
                if !dest.symlink_metadata()?.is_file() {
                    return Err(io::Error::other(format!("Ожидался файл {name}")));
                }
                fs::rename(&dest, &old)?;
                moves.push((old, dest.clone()));
            }
            let new = stage.join(name);
            fs::rename(&new, &dest)?;
            moves.push((dest, new));
        }
        start(id)
    })();
    if let Err(e) = result {
        let mut failed = false;
        for (from, to) in moves.into_iter().rev() {
            if fs::rename(from, to).is_err() {
                failed = true
            }
        }
        if failed {
            return Err(format!(
                "Ошибка отката. Резервная копия в {}. {e}",
                backup.display()
            ));
        }
        let _ = fs::remove_dir(backup);
        return Err(format!("Обновление отменено. {e}"));
    }
    for name in FILES {
        let _ = fs::remove_file(backup.join(name));
    }
    let _ = fs::remove_dir(backup);
    Ok(())
}

// Windows permits renaming the running executable, but deletion and re-opening
// the profile lock must wait until the previous process has actually exited.
pub fn finish_restart() {
    let Some((pid, id)) = std::env::var("RUSTBOX_RESTART").ok().and_then(|s| {
        let (pid, id) = s.split_once(':')?;
        Some((pid.parse::<u32>().ok()?, Uuid::parse_str(id).ok()?))
    }) else {
        return;
    };
    crate::windows::wait_for_exit(pid);
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = fs::remove_file(old_binary(dir, id));
    }
}

fn run(app: AppHandle, progress: Channel<String>) -> Result<bool> {
    let _guard = ENGINE_USE
        .try_lock()
        .map_err(|_| "Уже идёт обновление или URL Test")?;
    let client = client()?;
    let release = latest(&client)?;
    let Some(version) = release.newer(&app.package_info().version)? else {
        return Ok(false);
    };
    if cfg!(debug_assertions) {
        return Err(format!(
            "Доступна версия {version}. Установка доступна в релизной сборке RustBox"
        ));
    }
    let installed = matches!(bundle_type(), Some(BundleType::Nsis));
    let asset = release.asset(&version, installed)?;
    let exe = std::env::current_exe().map_err(err)?;
    let dir = exe
        .parent()
        .ok_or("Не удалось определить каталог RustBox")?;
    let data = app.path().app_local_data_dir().map_err(err)?;
    let stage = tempfile::Builder::new()
        .prefix(".rustbox-")
        .tempdir_in(if installed { &data } else { dir })
        .map_err(|e| format!("Не удалось создать каталог обновления. {e}"))?;
    let path = stage.path().join(&asset.name);
    let notify = |s: String| {
        let _ = progress.send(s);
    };
    notify(format!("Загрузка {version} · 0%"));
    download(&client, &version, asset, &path, |n| {
        notify(format!("Загрузка {version} · {n}%"))
    })?;
    if !installed {
        if !exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("rustbox.exe"))
        {
            return Err("Для обновления верните приложению имя rustbox.exe".into());
        }
        notify("Распаковка…".into());
        unpack(&path, stage.path())?;
    }
    notify("Установка и перезапуск…".into());
    {
        let shared = app.state::<Shared>();
        let mut core = shared.lock().map_err(err)?;
        core.install(|| {
            if installed {
                let setup = data.join("rustbox-update.exe");
                fs::rename(path, &setup).map_err(err)?;
                Command::new(&setup)
                    .args(["/P", "/UPDATE", "/R"])
                    .spawn()
                    .map_err(err)?;
                Ok(())
            } else {
                swap_portable(dir, stage.path(), |id| {
                    restart_command(&exe, id).spawn().map(|_| ())
                })
            }
        })?;
    }
    drop(stage);
    app.exit(0);
    Ok(true)
}

#[tauri::command]
pub async fn install_update(app: AppHandle, progress: Channel<String>) -> Result<bool> {
    worker(move || run(app, progress)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_stable_versions() {
        let current = Version::new(0, 9, 9);
        let mut release = Release {
            tag_name: "v0.10.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![],
        };
        assert_eq!(
            release.newer(&current).unwrap(),
            Some(Version::new(0, 10, 0))
        );
        release.draft = true;
        assert_eq!(release.newer(&current).unwrap(), None);
        release.draft = false;
        for tag in ["v0.9.8", "v0.9.9", "v1.0.0-rc.1"] {
            release.tag_name = tag.into();
            assert_eq!(release.newer(&current).unwrap(), None);
        }
        release.tag_name = "v1/../../evil".into();
        assert!(release.newer(&current).is_err());
    }

    #[test]
    fn rejects_missing_digest_truncation_and_corruption() {
        let mut asset = Asset {
            name: "test.zip".into(),
            size: 3,
            digest: Some(format!("sha256:{}", hex::encode(Sha256::digest(b"abc")))),
        };
        let copy = |data: &[u8], asset: &Asset| verified_copy(data, io::sink(), asset, |_| {});
        copy(b"abc", &asset).unwrap();
        assert!(copy(b"ab", &asset).is_err());
        assert!(copy(b"abc0", &asset).is_err());
        assert!(copy(b"abd", &asset).is_err());
        asset.digest = None;
        assert!(copy(b"abc", &asset).is_err());
    }

    #[test]
    fn portable_rollback_preserves_originals_on_launch_failure() {
        let dir = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(dir.path()).unwrap();
        for name in FILES {
            fs::write(dir.path().join(name), b"original").unwrap();
            fs::write(stage.path().join(name), b"replacement").unwrap();
        }
        fs::write(dir.path().join("other.txt"), b"untouched").unwrap();
        let result = swap_portable(dir.path(), stage.path(), |_| {
            Command::new(dir.path().join("rustbox.exe"))
                .spawn()
                .map(|_| ())
        });
        assert!(result.is_err());
        for name in FILES {
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"original");
        }
        assert_eq!(
            fs::read(dir.path().join("other.txt")).unwrap(),
            b"untouched"
        );
    }

    #[test]
    fn portable_restart_while_old_binary_is_running() {
        const TEST: &str = "updater::tests::portable_restart_while_old_binary_is_running";
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        if exe.file_name().unwrap() == "rustbox.exe" && dir.join("update-test.marker").is_file() {
            if std::env::var_os("RUSTBOX_RESTART").is_some() {
                finish_restart();
                assert_eq!(fs::read(dir.join("sing-box.exe")).unwrap(), b"updated");
                fs::write(dir.join("restart-complete"), b"ok").unwrap();
                return;
            }
            let stage = tempfile::tempdir_in(dir).unwrap();
            for &name in FILES {
                if name == "rustbox.exe" {
                    fs::copy(&exe, stage.path().join(name)).unwrap();
                } else {
                    fs::write(stage.path().join(name), b"updated").unwrap();
                }
            }
            swap_portable(dir, stage.path(), |id| {
                restart_command(&exe, id)
                    .args(["--exact", TEST])
                    .spawn()
                    .map(|_| ())
            })
            .unwrap();
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("rustbox.exe");
        fs::copy(&exe, &target).unwrap();
        fs::write(root.path().join("update-test.marker"), b"").unwrap();
        let output = Command::new(target)
            .env_remove("RUSTBOX_RESTART")
            .args(["--exact", TEST])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let start = std::time::Instant::now();
        while !root.path().join("restart-complete").exists() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            !fs::read_dir(root.path())
                .unwrap()
                .flatten()
                .any(|f| f.path().extension().is_some_and(|x| x == "old"))
        );
    }

    #[test]
    #[ignore = "downloads both public GitHub release assets"]
    fn check_published_assets() {
        let client = client().unwrap();
        let release = latest(&client).unwrap();
        let version = release.newer(&Version::new(0, 0, 0)).unwrap().unwrap();
        for installed in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let asset = release.asset(&version, installed).unwrap();
            let path = dir.path().join(&asset.name);
            download(&client, &version, asset, &path, |_| {}).unwrap();
            if !installed {
                unpack(&path, dir.path()).unwrap();
            }
            println!("Verified {} ({} bytes)", asset.name, asset.size);
        }
    }
}
