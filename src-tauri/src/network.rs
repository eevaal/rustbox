use crate::model::{Result, err};
use ::windows::Networking::Connectivity::{
    ConnectionProfile, NetworkConnectivityLevel, NetworkInformation,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::Ipv4Addr};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Policy {
    pub sites: BTreeMap<String, String>,
    pub pool: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Sharing {
    pub network: String,
    pub address: Ipv4Addr,
    pub prefix: u8,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl Sharing {
    pub fn subnet(&self) -> Result<String> {
        if !self.address.is_private()
            || !(8..=30).contains(&self.prefix)
            || self.prefix
                < match self.address.octets()[0] {
                    10 => 8,
                    172 => 12,
                    _ => 16,
                }
            || self.port < 1024
            || self.username.trim().is_empty()
            || self.username.contains(':')
            || self.password.trim().chars().count() < 12
            || [&self.username, &self.password]
                .iter()
                .any(|s| s.len() > 255 || s.chars().any(char::is_control))
        {
            return Err(
                "Нужны частный IPv4, порт 1024–65535, логин без двоеточия и пароль от 12 символов"
                    .into(),
            );
        }
        let base = self.address.to_bits() & (u32::MAX << (32 - self.prefix));
        Ok(format!("{}/{}", Ipv4Addr::from_bits(base), self.prefix))
    }
}

#[derive(Serialize, Default, PartialEq, Clone, Debug)]
pub struct Link {
    pub name: String,
    pub address: Option<Ipv4Addr>,
    pub prefix: Option<u8>,
}

impl Link {
    pub fn matches(&self, share: &Sharing) -> bool {
        self.name == share.network
            && self.address == Some(share.address)
            && self.prefix == Some(share.prefix)
    }
}

fn describe(profile: ConnectionProfile) -> Option<Link> {
    if profile.GetNetworkConnectivityLevel().ok()? == NetworkConnectivityLevel::None {
        return None;
    }
    let adapter = profile.NetworkAdapter().ok()?;
    let kind = match adapter.IanaInterfaceType().ok()? {
        6 => "Ethernet",
        71 => "Wi-Fi",
        _ => return None,
    };
    let name = profile.ProfileName().ok()?.to_string();
    if name.is_empty() {
        return None;
    }
    let mut link = Link {
        name: format!("{kind} · {name}"),
        ..Default::default()
    };
    let id = adapter.NetworkAdapterId().ok()?;
    for host in NetworkInformation::GetHostNames().ok()? {
        let Ok(info) = host.IPInformation() else {
            continue;
        };
        if info
            .NetworkAdapter()
            .and_then(|a| a.NetworkAdapterId())
            .ok()
            != Some(id)
        {
            continue;
        }
        if let Ok(address) = host.CanonicalName().ok()?.to_string().parse::<Ipv4Addr>()
            && address.is_private()
        {
            if address == Ipv4Addr::new(172, 19, 0, 1)
                && info.PrefixLength().and_then(|p| p.Value()).ok() == Some(30)
            {
                return None;
            }
            link.address = Some(address);
            link.prefix = info.PrefixLength().and_then(|p| p.Value()).ok();
            break;
        }
    }
    Some(link)
}

pub fn current() -> Result<Option<Link>> {
    if let Ok(profile) = NetworkInformation::GetInternetConnectionProfile()
        && let Some(link) = describe(profile)
    {
        return Ok(Some(link));
    }
    // A TUN adapter can become the default. Only consider physical link types.
    let profiles = NetworkInformation::GetConnectionProfiles().map_err(err)?;
    Ok(profiles.into_iter().filter_map(describe).next())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_network_inventory() {
        current().unwrap();
    }
    #[test]
    fn sharing_is_private_and_authenticated() {
        let mut share = Sharing {
            network: "LAN".into(),
            address: "192.168.42.120".parse().unwrap(),
            prefix: 24,
            port: 1080,
            username: "user".into(),
            password: "long-enough-for-testing".into(),
        };
        assert_eq!(share.subnet().unwrap(), "192.168.42.0/24");
        share.prefix = 8;
        assert!(share.subnet().is_err());
        share.prefix = 24;
        share.password.clear();
        assert!(share.subnet().is_err());
    }
}
