use crate::{
    model::{Mode, Result, err},
    windows,
};
use std::{fs, path::Path};

// Persist intent before changing Windows. A killed parent cannot run Drop.
const TUN: &str = "tun.pending";
const PROXY: &str = "proxy.pending";

pub fn arm(dir: &Path, port: Option<u16>) -> Result<()> {
    let temp = dir.join("network.tmp");
    let target = if port.is_some() { PROXY } else { TUN };
    fs::write(&temp, port.map(|p| p.to_string()).unwrap_or_default()).map_err(err)?;
    windows::replace(&temp, &dir.join(target))
}

pub fn finish(dir: &Path, mode: Mode) -> Result<()> {
    let file = match mode {
        Mode::Off => return Ok(()),
        Mode::Proxy => PROXY,
        Mode::TUN => TUN,
    };
    match fs::remove_file(dir.join(file)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(err),
    }
}

pub fn recover(dir: &Path, manual: bool) -> Result<bool> {
    recover_with(
        dir,
        manual,
        windows::clear_owned_proxy,
        windows::recover_tunnel,
    )
}

fn recover_with(
    dir: &Path,
    manual: bool,
    clear_proxy: impl FnOnce(u16) -> Result<()>,
    clear_tunnel: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    // Both markers may survive a crash. A bad proxy marker must not prevent
    // tunnel cleanup. Keep the failed marker for the next recovery attempt.
    let proxy = (|| -> Result<bool> {
        let path = dir.join(PROXY);
        if !path.try_exists().map_err(err)? {
            return Ok(false);
        }
        let port = fs::read_to_string(path)
            .map_err(err)?
            .parse()
            .map_err(err)?;
        clear_proxy(port)?;
        finish(dir, Mode::Proxy)?;
        Ok(true)
    })();
    let tunnel = (|| -> Result<bool> {
        if !manual && !dir.join(TUN).try_exists().map_err(err)? {
            return Ok(false);
        }
        clear_tunnel()?;
        finish(dir, Mode::TUN)?;
        Ok(true)
    })();
    match (proxy, tunnel) {
        (Ok(p), Ok(t)) => Ok(p || t),
        (Err(p), Err(t)) => Err(format!("{p} · {t}")),
        (Err(e), _) | (_, Err(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_shutdown_disarms_crash_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        arm(path, None).unwrap();
        arm(path, Some(12345)).unwrap();
        assert_eq!(fs::read_to_string(path.join(PROXY)).unwrap(), "12345");
        finish(path, Mode::Proxy).unwrap();
        assert!(path.join(TUN).exists());
        finish(path, Mode::TUN).unwrap();
        assert!(!recover(path, false).unwrap());
    }

    #[test]
    fn recovery_retries_only_unfinished_work() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        arm(path, None).unwrap();
        arm(path, Some(12345)).unwrap();
        let result = recover_with(
            path,
            false,
            |port| {
                assert_eq!(port, 12345);
                Ok(())
            },
            || Err("access denied".into()),
        );
        assert_eq!(result.unwrap_err(), "access denied");
        assert!(!path.join(PROXY).exists());
        assert!(path.join(TUN).exists());
        assert!(recover_with(path, false, |_| unreachable!(), || Ok(())).unwrap());
        assert!(!path.join(TUN).exists());
        assert!(recover_with(path, true, |_| unreachable!(), || Ok(())).unwrap());
    }

    #[test]
    fn malformed_proxy_marker_cannot_block_tunnel_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        arm(path, None).unwrap();
        fs::write(path.join(PROXY), b"bad").unwrap();
        assert!(recover_with(path, false, |_| unreachable!(), || Ok(())).is_err());
        assert!(!path.join(TUN).exists());
        assert!(path.join(PROXY).exists());
    }
}
