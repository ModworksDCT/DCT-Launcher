//! The few things only Windows itself can answer.
use std::ffi::{OsString, c_void};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::SystemTime;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::*;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, SwitchToThisWindow};

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn text(buf: &[u16]) -> OsString {
    OsString::from_wide(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

/// A handle that is closed when it goes.
pub struct Handle(HANDLE);
unsafe impl Send for Handle {}
impl Handle {
    fn new(h: HANDLE) -> Option<Handle> {
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }
    /// Waits until a process has ended or an event is set.
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
    pub fn set(&self) {
        unsafe { SetEvent(self.0) };
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// Programs -----------------------------------------------------------------------------

pub fn process_ids(exe: &str) -> impl Iterator<Item = u32> {
    let mut found = vec![];
    unsafe {
        if let Some(all) = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)) {
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
            let mut more = Process32FirstW(all.0, &mut e);
            while more != 0 {
                if text(&e.szExeFile).eq_ignore_ascii_case(exe) {
                    found.push(e.th32ProcessID);
                }
                more = Process32NextW(all.0, &mut e);
            }
        }
    }
    found.into_iter()
}

pub fn process_path(id: u32) -> Option<PathBuf> {
    unsafe {
        let p = Handle::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id))?;
        let mut buf = vec![0u16; 32768];
        let mut n = buf.len() as u32;
        (QueryFullProcessImageNameW(p.0, 0, buf.as_mut_ptr(), &mut n) != 0).then(|| text(&buf[..n as usize]).into())
    }
}

/// To wait for the end of a program. None if it is gone already.
pub fn process(id: u32) -> Option<Handle> {
    unsafe { Handle::new(OpenProcess(PROCESS_SYNCHRONIZE, 0, id)) }
}

/// None if another launcher holds it already.
pub fn only_one(name: &str) -> Option<Handle> {
    unsafe {
        let h = Handle::new(CreateMutexW(null(), 1, wide(name).as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS { None } else { h }
    }
}

pub fn new_event(name: &str) -> Option<Handle> {
    unsafe { Handle::new(CreateEventW(null(), 1, 0, wide(name).as_ptr())) }
}

pub fn open_event(name: &str) -> Option<Handle> {
    unsafe { Handle::new(OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr())) }
}

/// Opens a folder, a web page or a steam:// address with the program Windows uses for it.
pub fn open(target: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
    let r = unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(target).as_ptr(), null(), null(), SW_SHOWNORMAL) };
    if r as usize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Brings the open launcher to the front, for a second start.
pub fn show_window(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe {
        let w = FindWindowW(null(), wide(title).as_ptr());
        if !w.is_null() {
            SwitchToThisWindow(w, 1);
        }
    }
}

// Folders and settings of Windows --------------------------------------------------------

fn known_folder(id: &windows_sys::core::GUID) -> PathBuf {
    unsafe {
        let mut p: *mut u16 = null_mut();
        let ok = SHGetKnownFolderPath(id, 0, null_mut(), &mut p) >= 0 && !p.is_null();
        let path = if ok {
            let n = (0..).take_while(|i| *p.add(*i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(p, n)).into()
        } else {
            std::env::temp_dir()
        };
        CoTaskMemFree(p as *const c_void);
        path
    }
}
pub fn documents() -> PathBuf {
    known_folder(&FOLDERID_Documents)
}
pub fn local_app_data() -> PathBuf {
    known_folder(&FOLDERID_LocalAppData)
}
pub fn user_profile() -> PathBuf {
    known_folder(&FOLDERID_Profile)
}

fn registry(root: HKEY, key: &str, name: &str, kind: u32, buf: &mut [u16]) -> bool {
    let mut n = size_of_val(buf) as u32;
    unsafe { RegGetValueW(root, wide(key).as_ptr(), wide(name).as_ptr(), kind, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut n) == ERROR_SUCCESS }
}

pub fn registry_text(user: bool, key: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 4096];
    let root = if user { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
    registry(root, key, name, RRF_RT_REG_SZ, &mut buf).then(|| text(&buf).to_string_lossy().into_owned())
}

/// The proxy from the Windows settings, as "host:port".
pub fn proxy() -> Option<String> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let mut on = [0u16; 2];
    if !registry(HKEY_CURRENT_USER, KEY, "ProxyEnable", RRF_RT_REG_DWORD, &mut on) || on[0] == 0 {
        return None;
    }
    // One address for everything, or "http=a:1;https=b:2".
    let all = registry_text(true, KEY, "ProxyServer")?;
    let one = if all.contains('=') { all.split(';').find_map(|p| p.trim().strip_prefix("https="))? } else { &all };
    Some(one.trim_start_matches("http://").to_string()).filter(|p| !p.is_empty())
}

/// For reports, such as "Windows 26100".
pub fn system() -> String {
    format!("Windows {}", registry_text(false, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").unwrap_or_default())
}

/// Where Steam says it is.
pub fn steam_folders() -> Vec<PathBuf> {
    let all = [registry_text(true, r"Software\Valve\Steam", "SteamPath"), registry_text(false, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath")];
    all.into_iter().flatten().map(PathBuf::from).collect()
}

/// Windows starts every .exe.
pub fn make_runnable(_: &Path) -> io::Result<()> {
    Ok(())
}

/// The language of Windows, such as "de".
pub fn language() -> String {
    let mut buf = [0u16; 85];
    unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, buf.as_mut_ptr(), buf.len() as i32, 0) };
    text(&buf).to_string_lossy().split('-').next().unwrap_or("").to_lowercase()
}

/// How a language writes decimals and thousands.
pub fn separators(locale: &str) -> (String, String) {
    let get = |what: u32| {
        let mut buf = [0u16; 16];
        unsafe { GetLocaleInfoEx(wide(locale).as_ptr(), what, buf.as_mut_ptr(), buf.len() as i32) };
        text(&buf).to_string_lossy().into_owned()
    };
    (get(LOCALE_SDECIMAL), get(LOCALE_STHOUSAND))
}

pub fn date(locale: &str, picture: &str, d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let day = SYSTEMTIME { wYear: d.year() as u16, wMonth: d.month() as u16, wDay: d.day() as u16, ..unsafe { std::mem::zeroed() } };
    let mut buf = [0u16; 80];
    unsafe { GetDateFormatEx(wide(locale).as_ptr(), 0, &day, wide(picture).as_ptr(), buf.as_mut_ptr(), buf.len() as i32, null()) };
    text(&buf).to_string_lossy().into_owned()
}

/// Gives a folder a new creation time.
pub fn set_created(path: &Path, time: SystemTime) -> io::Result<()> {
    let f = fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
    f.set_times(fs::FileTimes::new().set_created(time))
}
