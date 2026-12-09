//! Read-only native evidence collector. No registry writes, config reads, service
//! start/stop, credentials, or test switches. Every unavailable fact fails closed.
use super::asopo_host_authority_policy::{self as policy, Evidence};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::{Path, PathBuf}};
use windows::{core::PWSTR, Win32::{
    Foundation::{CloseHandle, HANDLE, FILETIME},
    Security::{GetTokenInformation, IsWellKnownSid, TokenUser, TOKEN_QUERY, TOKEN_USER, WinLocalSystemSid},
    System::{
        Threading::{GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes,
            OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_NAME_WIN32},
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW,
            PROCESSENTRY32W, TH32CS_SNAPPROCESS},
    },
}};
use windows_service::{service::{ServiceAccess, ServiceState, ServiceType},
    service_manager::{ServiceManager, ServiceManagerAccess}};

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle { fn drop(&mut self) { unsafe { let _=CloseHandle(self.0); } } }
fn open_process(pid:u32) -> Option<OwnedHandle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,false,pid).ok().map(OwnedHandle) }
}
fn token_is_system(process:HANDLE) -> Option<bool> {
    unsafe {
        let mut token=HANDLE::default();
        OpenProcessToken(process,TOKEN_QUERY,&mut token).ok()?;
        let token=OwnedHandle(token);
        let mut bytes=0u32;
        let _=GetTokenInformation(token.0,TokenUser,None,0,&mut bytes);
        if bytes < std::mem::size_of::<TOKEN_USER>() as u32 || bytes > 65536 {return None;}
        // usize allocation provides TOKEN_USER alignment; SID remains alive until comparison.
        let mut data=vec![0usize;(bytes as usize+std::mem::size_of::<usize>()-1)/std::mem::size_of::<usize>()];
        GetTokenInformation(token.0,TokenUser,Some(data.as_mut_ptr().cast()),bytes,&mut bytes).ok()?;
        let user=&*(data.as_ptr() as *const TOKEN_USER);
        Some(IsWellKnownSid(user.User.Sid,WinLocalSystemSid).as_bool())
    }
}
fn process_image(process:HANDLE) -> Option<PathBuf> {
    unsafe {
        let mut data=vec![0u16;32768];let mut size=data.len() as u32;
        QueryFullProcessImageNameW(process,PROCESS_NAME_WIN32,PWSTR(data.as_mut_ptr()),&mut size).ok()?;
        Some(PathBuf::from(OsString::from_wide(&data[..size as usize])))
    }
}
fn creation_time(process:HANDLE) -> Option<u64> {
    unsafe {
        let mut c=FILETIME::default();let mut e=FILETIME::default();
        let mut k=FILETIME::default();let mut u=FILETIME::default();
        GetProcessTimes(process,&mut c,&mut e,&mut k,&mut u).ok()?;
        Some(((c.dwHighDateTime as u64)<<32)|c.dwLowDateTime as u64)
    }
}
fn process_alive(process:HANDLE) -> Option<bool> {
    unsafe {let mut code=0u32;GetExitCodeProcess(process,&mut code).ok()?;Some(code==259)}
}
fn parent_pid(pid:u32) -> Option<u32> {
    unsafe {
        let snap=OwnedHandle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0).ok()?);
        let mut entry=PROCESSENTRY32W::default();entry.dwSize=std::mem::size_of::<PROCESSENTRY32W>() as u32;
        Process32FirstW(snap.0,&mut entry).ok()?;
        loop {
            if entry.th32ProcessID==pid {return Some(entry.th32ParentProcessID);}
            if Process32NextW(snap.0,&mut entry).is_err(){return None;}
        }
    }
}
fn same_image(a:&Path,b:&Path) -> bool {
    match (std::fs::canonicalize(a),std::fs::canonicalize(b)) {
        (Ok(a),Ok(b))=>a.as_os_str().to_string_lossy().to_lowercase()==b.as_os_str().to_string_lossy().to_lowercase(),
        _=>false,
    }
}
/// Native probes used by the non-invasive harness as well as production.
/// Successful API calls do NOT imply Host authority (ordinary admin is not SYSTEM).
pub fn current_process_probe() -> Option<(bool,u32,u32,u64,PathBuf)> {
    unsafe {
        let p=GetCurrentProcess();let pid=GetCurrentProcessId();
        Some((token_is_system(p)?,pid,parent_pid(pid)?,creation_time(p)?,process_image(p)?))
    }
}
pub fn collect(expected_exe:&Path) -> Option<Evidence> {
    let (system,pid,parent,created,image)=current_process_probe()?;
    let manager=ServiceManager::local_computer(None::<&str>,ServiceManagerAccess::CONNECT).ok()?;
    let service=manager.open_service("Asopo Host",ServiceAccess::QUERY_CONFIG|ServiceAccess::QUERY_STATUS).ok()?;
    let status=service.query_status().ok()?;
    let config=service.query_config().ok()?;
    let scm_pid=status.process_id?;
    let command=config.executable_path.to_str()?;
    let service_image=policy::service_executable(command)?;
    let account=config.account_name.as_ref()?.to_str()?;
    // Holding this process handle prevents PID reuse from changing the object
    // during the snapshot; creation ordering rejects a replacement service PID.
    let parent_process=open_process(scm_pid)?;
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    let e=Evidence {
        process_is_system:system,
        exact_server_args:args==vec![OsString::from("--server")],
        current_image_matches:same_image(&image,expected_exe),
        scm_exists:true,
        scm_running:status.current_state==ServiceState::Running,
        scm_own_process:config.service_type==ServiceType::OWN_PROCESS && status.service_type==ServiceType::OWN_PROCESS,
        scm_account_system:account.eq_ignore_ascii_case("LocalSystem") || account.eq_ignore_ascii_case(r"NT AUTHORITY\SYSTEM"),
        scm_command_matches:same_image(Path::new(service_image),expected_exe),
        scm_pid,process_pid:pid,parent_pid:parent,
        parent_alive:process_alive(parent_process.0)?,
        parent_is_system:token_is_system(parent_process.0)?,
        parent_image_matches:same_image(&process_image(parent_process.0)?,expected_exe),
        parent_created:creation_time(parent_process.0)?,process_created:created,
        scm_recheck_matches:{let again=service.query_status().ok()?;
            again.current_state==ServiceState::Running && again.process_id==Some(scm_pid)},
    };
    Some(e)
}
pub fn authorized(expected_exe:&Path) -> bool {
    collect(expected_exe).map(|e|policy::permits(&e)).unwrap_or(false)
}
