use std::path::Path;

pub(crate) fn openbb_health(root: &Path) -> String {
    let venv = super::trading_tools::openbb_venv_dir(root);
    if !venv.is_dir() {
        return format!("missing ({})", venv.display());
    }
    let python = if cfg!(windows) {
        venv.join("Scripts/python.exe")
    } else {
        venv.join("bin/python")
    };
    match std::fs::symlink_metadata(&python) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return format!("missing interpreter ({})", python.display());
        }
        Ok(_) if python.is_file() => {}
        _ => return format!("broken interpreter ({})", python.display()),
    }
    if !archon_policy::workspace::openbb_allowed(root) {
        return format!(
            "not probed (review {} with archon trust add)",
            root.display()
        );
    }
    let output = archon_shell::spawn::isolated_python(&python, "import openbb").output();
    match output {
        Ok(output) if output.status.success() => format!("healthy ({})", python.display()),
        _ => format!("broken ({})", python.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approve(root: &Path) {
        archon_policy::workspace::review(root)
            .unwrap()
            .for_session()
            .unwrap();
    }

    #[test]
    fn workspace_trust_openbb_reports_missing_interpreter_before_asking_for_approval() {
        let dir = tempfile::tempdir().unwrap();
        let venv = super::super::trading_tools::openbb_venv_dir(dir.path());
        std::fs::create_dir_all(&venv).unwrap();
        assert!(openbb_health(dir.path()).starts_with("missing interpreter"));
        approve(dir.path());
        assert!(openbb_health(dir.path()).starts_with("missing interpreter"));
        let file = venv.join(if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python"
        });
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "inert").unwrap();
        assert!(openbb_health(dir.path()).starts_with("not probed"));
    }

    #[cfg(unix)]
    #[test]
    fn openbb_health_distinguishes_missing_and_broken_interpreters() {
        let temp = tempfile::tempdir().unwrap();
        let venv = super::super::trading_tools::openbb_venv_dir(temp.path());
        let bin = venv.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let python = bin.join("python");
        std::fs::write(&python, "#!/bin/sh\nexit 17\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(openbb_health(temp.path()).starts_with("not probed"));
        approve(temp.path());
        assert!(openbb_health(temp.path()).starts_with("broken"));
        std::fs::remove_file(&python).unwrap();
        assert!(openbb_health(temp.path()).starts_with("missing"));
        std::os::unix::fs::symlink(bin.join("removed-python"), &python).unwrap();
        assert!(openbb_health(temp.path()).starts_with("broken"));
    }

    #[cfg(unix)]
    #[test]
    fn openbb_health_accepts_a_working_interpreter_import() {
        let temp = tempfile::tempdir().unwrap();
        let venv = super::super::trading_tools::openbb_venv_dir(temp.path());
        let bin = venv.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let python = bin.join("python");
        std::fs::write(
            &python,
            "#!/bin/sh\n[ \"$1\" = -I ] && [ \"$2\" = -c ] && [ \"$3\" = 'import openbb' ]\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(openbb_health(temp.path()).starts_with("not probed"));
        approve(temp.path());
        assert!(openbb_health(temp.path()).starts_with("healthy"));
    }
}
