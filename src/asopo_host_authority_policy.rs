//! Pure decision policy. Inputs are evidence collected from Win32/SCM, NOT config flags.
#[derive(Clone, Debug, Default)]
pub struct Evidence {
    pub process_is_system: bool,
    pub exact_server_args: bool,
    pub current_image_matches: bool,
    pub scm_exists: bool,
    pub scm_running: bool,
    pub scm_own_process: bool,
    pub scm_account_system: bool,
    pub scm_command_matches: bool,
    pub scm_pid: u32,
    pub process_pid: u32,
    pub parent_pid: u32,
    pub parent_alive: bool,
    pub parent_is_system: bool,
    pub parent_image_matches: bool,
    pub parent_created: u64,
    pub process_created: u64,
    pub scm_recheck_matches: bool,
}
pub fn permits(e: &Evidence) -> bool {
    e.process_is_system && e.exact_server_args && e.current_image_matches
        && e.scm_exists && e.scm_running && e.scm_own_process
        && e.scm_account_system && e.scm_command_matches && e.scm_recheck_matches
        && e.scm_pid != 0 && e.process_pid != 0 && e.process_pid != e.scm_pid
        && e.parent_pid == e.scm_pid && e.parent_alive && e.parent_is_system
        && e.parent_image_matches && e.parent_created != 0
        && e.process_created > e.parent_created
}
pub fn accepts_session(e: &Evidence, persisted_credential: bool) -> bool {
    permits(e) && persisted_credential
}
// MSI's explicit quoted command only. No extra switches, shell, env expansion or
// unquoted search-path ambiguity. Canonical filesystem identity is checked separately.
pub fn service_executable(command: &str) -> Option<&str> {
    let inner = command.strip_prefix('"')?;
    let end=inner.find('"')?;
    if inner.get(end+1..)? != " --service" || end == 0 { return None; }
    Some(&inner[..end])
}
#[cfg(test)]
mod tests {
    use super::*;
    fn valid_fixture() -> Evidence { Evidence {
        process_is_system:true, exact_server_args:true, current_image_matches:true,
        scm_exists:true, scm_running:true, scm_own_process:true, scm_account_system:true,
        scm_command_matches:true, scm_pid:10, process_pid:11, parent_pid:10,
        parent_alive:true, parent_is_system:true, parent_image_matches:true,
        parent_created:100, process_created:200, scm_recheck_matches:true,
    }}
    #[test] fn positive_service_child_fixture_requires_credential() {
        let e=valid_fixture();assert!(permits(&e));assert!(accepts_session(&e,true));
        assert!(!accepts_session(&e,false));
    }
    #[test] fn user_and_elevated_admin_are_not_system() {
        for _identity in ["ordinary user","elevated administrator"] {
            let mut e=valid_fixture();e.process_is_system=false;
            assert!(!accepts_session(&e,true)); // even valid synthetic config cannot authorize
        }
    }
    #[test] fn rejects_every_missing_authority_fact() {
        let base=valid_fixture();
        let mut cases=Vec::new();
        macro_rules! missing { ($f:ident) => {{let mut e=base.clone();e.$f=false;cases.push(e);}} }
        missing!(exact_server_args);missing!(current_image_matches);missing!(scm_exists);
        missing!(scm_running);missing!(scm_own_process);missing!(scm_account_system);
        missing!(scm_command_matches);missing!(parent_alive);missing!(parent_is_system);
        missing!(parent_image_matches);missing!(scm_recheck_matches);
        for e in cases {assert!(!accepts_session(&e,true),"{:?}",e);}
    }
    #[test] fn unrelated_parent_pid_reuse_and_service_self_rejected() {
        let mut e=valid_fixture();e.parent_pid=88;assert!(!permits(&e));
        e=valid_fixture();e.scm_pid=0;assert!(!permits(&e));
        e=valid_fixture();e.process_pid=e.scm_pid;assert!(!permits(&e));
        e=valid_fixture();e.parent_created=e.process_created+1;assert!(!permits(&e));
        e=valid_fixture();e.parent_created=0;assert!(!permits(&e));
    }
    #[test] fn transition_to_stop_or_replacement_revokes() {
        let mut e=valid_fixture();assert!(accepts_session(&e,true));
        e.scm_running=false;assert!(!accepts_session(&e,true));
        e=valid_fixture();e.scm_pid=12;assert!(!accepts_session(&e,true));
    }
    #[test] fn only_exact_quoted_service_command() {
        assert_eq!(service_executable(r#""C:\Program Files\Asopo Host\Asopo Host.exe" --service"#),Some(r"C:\Program Files\Asopo Host\Asopo Host.exe"));
        for c in ["",r"C:\Host.exe --service",r#""C:\Host.exe" --server"#,r#""C:\Host.exe" --service --other"#,r#""C:\Host.exe" --service "#] {
            assert_eq!(service_executable(c),None);
        }
    }
}
