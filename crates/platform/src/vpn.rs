//! The VPN connections that are set up in Windows: which there are, and connecting them.
//!
//! Windows keeps them in its phone book, as it did for modems, and lists all of them there. The newer interface knows the password that was
//! typed in the settings and also the VPNs of apps from the Store, but leaves some out, such as those an installer has made. So each does
//! what it does best.
use crate::util::text;
use std::collections::HashSet;
use windows::core::*;
use windows::Networking::Vpn::*;
use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::NetworkManagement::Rras::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

/// Where Windows lets the user set them up, and asks for a password.
pub const PAGE: &str = "ms-settings:network-vpn";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vpn {
    pub name: String,
    pub connected: bool,
}

// The newer interface.

fn profiles() -> Result<(VpnManagementAgent, Vec<IVpnProfile>)> {
    let a = VpnManagementAgent::new()?;
    let all = a.GetProfilesAsync()?.join()?.into_iter().collect();
    Ok((a, all))
}
fn modern() -> Vec<Vpn> {
    let one = |p: &IVpnProfile| {
        // Those of apps from the Store have a type of their own.
        let state = p.cast::<VpnNativeProfile>().and_then(|p| p.ConnectionStatus()).or_else(|_| p.cast::<VpnPlugInProfile>()?.ConnectionStatus());
        Some(Vpn { name: p.ProfileName().ok()?.to_string(), connected: state == Ok(VpnManagementConnectionStatus::Connected) })
    };
    profiles().map_or(vec![], |(_, all)| all.iter().filter_map(one).collect())
}
/// Nothing if it does not know this one.
fn switch_modern(name: &str, on: bool) -> Option<bool> {
    let (a, all) = profiles().ok()?;
    let p = all.into_iter().find(|p| p.ProfileName().is_ok_and(|n| n == name))?;
    let r = if on { a.ConnectProfileAsync(&p) } else { a.DisconnectProfileAsync(&p) };
    Some(r.and_then(|r| r.join()) == Ok(VpnManagementErrorStatus::Ok))
}

// The phone book.

/// The names in it that stand for a VPN. There may still be modems, and providers with a password.
fn book() -> Vec<String> {
    unsafe {
        let one = RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, ..Default::default() };
        let (mut size, mut n) = (one.dwSize, 0);
        let mut all = vec![one];
        // The first answer only says how much room is needed.
        if RasEnumEntriesW(None, None, Some(all.as_mut_ptr()), &mut size, &mut n) != 0 {
            all = vec![one; (size as usize).div_ceil(size_of::<RASENTRYNAMEW>()).max(1)];
            if RasEnumEntriesW(None, None, Some(all.as_mut_ptr()), &mut size, &mut n) != 0 {
                return vec![];
            }
        }
        all.truncate(n as usize);
        let names = all.iter().map(|e| text(&{ e.szEntryName }));
        names.filter(|n| is_vpn(n)).collect()
    }
}
fn is_vpn(name: &str) -> bool {
    unsafe {
        let mut size = 0;
        RasGetEntryPropertiesW(None, &HSTRING::from(name), None, &mut size, None, None);
        // It comes with a list of telephone numbers behind it.
        let mut room = vec![0u64; (size as usize).max(size_of::<RASENTRYW>()).div_ceil(8)];
        let e = room.as_mut_ptr() as *mut RASENTRYW;
        (*e).dwSize = size_of::<RASENTRYW>() as u32;
        size = room.len() as u32 * 8;
        RasGetEntryPropertiesW(None, &HSTRING::from(name), Some(e), &mut size, None, None) == 0 && (*e).dwType == RASET_Vpn
    }
}
/// What is connected through it, or about to be.
fn calls() -> Vec<(String, HRASCONN)> {
    unsafe {
        let one = RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() };
        let mut all = vec![one; 16];
        let (mut size, mut n) = ((all.len() * size_of::<RASCONNW>()) as u32, 0);
        if RasEnumConnectionsW(Some(all.as_mut_ptr()), &mut size, &mut n) != 0 {
            return vec![];
        }
        all.truncate(n as usize);
        all.iter().map(|c| (text(&{ c.szEntryName }), c.hrasconn)).collect()
    }
}
fn is_up(c: HRASCONN) -> bool {
    let mut s = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..Default::default() };
    unsafe { RasGetConnectStatusW(c, &mut s) == 0 && s.rasconnstate == RASCS_Connected }
}
/// Blocks until it is connected, or not.
fn call(name: &str) -> bool {
    unsafe {
        let mut p = RASDIALPARAMSW { dwSize: size_of::<RASDIALPARAMSW>() as u32, ..Default::default() };
        let mut entry = [0u16; 257];
        name.encode_utf16().take(256).enumerate().for_each(|(i, c)| entry[i] = c);
        p.szEntryName = entry;
        // The name and password that were kept with it, if there are any.
        let mut kept = BOOL::default();
        RasGetEntryDialParamsW(None, &mut p, &mut kept);
        let mut c = HRASCONN::default();
        let done = RasDialW(None, None, &p, 0, None, &mut c) == 0;
        if !done && !c.is_invalid() {
            RasHangUpW(c);
        }
        done
    }
}
fn hang_up(name: &str) -> bool {
    let mut all = calls().into_iter().filter(|c| c.0 == name).peekable();
    all.peek().is_some() && all.all(|c| unsafe { RasHangUpW(c.1) } == 0)
}

/// All of them, by name.
pub fn list() -> Vec<Vpn> {
    let mut all = modern();
    let known: HashSet<String> = all.iter().map(|v| v.name.clone()).collect();
    let calls = calls();
    all.extend(book().into_iter().filter(|n| !known.contains(n)).map(|name| Vpn { connected: calls.iter().any(|c| c.0 == name && is_up(c.1)), name }));
    all.sort_by_key(|v| v.name.to_lowercase());
    all
}
/// Whether that worked. It can take long, and somebody may have to approve it on a phone.
pub fn switch(name: &str, on: bool) -> bool {
    switch_modern(name, on).unwrap_or_else(|| if on { call(name) } else { hang_up(name) })
}
/// Reports whenever one of them is connected or let go, whoever did it.
pub fn watch(post: impl Fn() + Send + 'static) {
    crate::util::thread("vpn-watch", move || unsafe {
        let Ok(e) = CreateEventW(None, false, false, None) else { return };
        let everything = HRASCONN(INVALID_HANDLE_VALUE.0);
        if RasConnectionNotificationW(everything, e, RASCN_Connection | RASCN_Disconnection) == 0 {
            while WaitForSingleObject(e, INFINITE).0 == 0 {
                post();
            }
        }
        let _ = CloseHandle(e);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_not_there_cannot_be_connected() {
        crate::util::keep_objects();
        let name = "smooth test: no such connection";
        assert!(!is_vpn(name));
        assert!(!switch(name, true));
        assert!(!switch(name, false));
        let all = list();
        assert!(all.iter().all(|v| !v.name.is_empty()));
        let names: HashSet<_> = all.iter().map(|v| &v.name).collect();
        assert_eq!(names.len(), all.len(), "each of them once");
    }
}
