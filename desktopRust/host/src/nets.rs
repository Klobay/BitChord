//! The networks this computer is on, and what it is called there.
use std::net::Ipv4Addr;

/// This computer's own addresses, and the ones that lead out of its networks.
pub fn all() -> (Vec<Ipv4Addr>, Vec<Ipv4Addr>) {
    let (mut own, mut gates) = way::all();
    own.retain(|a| !a.is_loopback() && !a.is_link_local() && !a.is_unspecified());
    gates.retain(|a| !a.is_unspecified());
    for v in [&mut own, &mut gates] { v.sort(); v.dedup() }
    (own, gates)
}
/// What this computer is called.
pub fn name() -> String {
    let n = std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok()).unwrap_or_default();
    Some(n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "PC".into())
}
/// Whether it can be carried about: it has a battery.
pub fn laptop() -> bool { way::battery() }

#[cfg(windows)]
mod way {
    use std::net::Ipv4Addr;
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKET_ADDRESS};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    unsafe fn v4(a: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
        let s = a.lpSockaddr;
        if s.is_null() || (*s).sa_family != AF_INET { return None }
        Some(Ipv4Addr::from(u32::from_be((*(s as *const SOCKADDR_IN)).sin_addr.S_un.S_addr)))
    }
    pub fn all() -> (Vec<Ipv4Addr>, Vec<Ipv4Addr>) {
        let (mut own, mut gates) = (vec![], vec![]);
        // In words of eight bytes, since what is written there is to stand on such.
        let mut room = vec![0u64; 2048];
        let how = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        for _ in 0..4 {
            let mut size = (room.len() * 8) as u32;
            let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, how, None, Some(room.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
            // It was too little.
            if r == 111 { room.resize(size as usize / 8 + 1024, 0); continue }
            if r != 0 { return (own, gates) }
            let mut at = room.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while let Some(a) = unsafe { at.as_ref() } {
                if a.OperStatus == IfOperStatusUp { unsafe {
                    let mut u = a.FirstUnicastAddress;
                    while let Some(x) = u.as_ref() { own.extend(v4(&x.Address)); u = x.Next }
                    let mut g = a.FirstGatewayAddress;
                    while let Some(x) = g.as_ref() { gates.extend(v4(&x.Address)); g = x.Next }
                } }
                at = a.Next;
            }
            break;
        }
        (own, gates)
    }
    pub fn battery() -> bool {
        let mut p = SYSTEM_POWER_STATUS::default();
        // 128 is "no battery", 255 "not known".
        unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.BatteryFlag & 128 == 0
    }
}
/// Elsewhere the app is only built for trying things out: the one address the way out begins at will do.
#[cfg(not(windows))]
mod way {
    use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
    pub fn all() -> (Vec<Ipv4Addr>, Vec<Ipv4Addr>) {
        let own = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()));
        let gates = std::fs::read_to_string("/proc/net/route").unwrap_or_default().lines().skip(1).filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            if c.get(1) != Some(&"00000000") { return None }
            u32::from_str_radix(c.get(2)?, 16).ok().map(|a| Ipv4Addr::from(a.to_le_bytes()))
        }).collect();
        (match own { Ok(SocketAddr::V4(a)) => vec![*a.ip()], _ => vec![] }, gates)
    }
    pub fn battery() -> bool { false }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_knows_where_it_is() {
        let (own, gates) = super::all();
        assert!(own.iter().chain(&gates).all(|a| !a.is_loopback() && !a.is_unspecified()), "{own:?} {gates:?}");
        assert!(!super::name().is_empty() && !super::name().contains('\n'));
        super::laptop();
    }
}
