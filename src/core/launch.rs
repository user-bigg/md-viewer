use std::{
    env, io,
    os::unix::process::{CommandExt, parent_id},
    path::{self, Path},
    process::{Command, Stdio},
};

const STAYS: &str = "MDV_STAYS";
const LAUNCHD: u32 = 1;

pub fn leave_terminal(file: Option<&Path>) -> bool {
    if parent_id() == LAUNCHD || env::var_os(STAYS).is_some() {
        return false;
    }
    let Ok(program) = env::current_exe().and_then(|program| program.canonicalize()) else {
        return false;
    };
    let Some(bundle) = bundle_of(&program) else {
        return false;
    };
    let file = file.map(|file| path::absolute(file).unwrap_or_else(|_| file.to_owned()));
    let is_missing = file.as_ref().is_some_and(|file| !file.exists());
    !is_missing && open(bundle, file.as_deref()) || start_apart(&program, file.as_deref()).is_ok()
}

fn bundle_of(program: &Path) -> Option<&Path> {
    let contents = program
        .parent()
        .filter(|folder| folder.ends_with("Contents/MacOS"))?;
    let bundle = contents.parent()?.parent()?;
    (bundle.extension()? == "app").then_some(bundle)
}

fn open(bundle: &Path, file: Option<&Path>) -> bool {
    let mut open = Command::new("/usr/bin/open");
    open.arg("-a").arg(bundle).args(file);
    let status = open.stdin(Stdio::null()).stderr(Stdio::null()).status();
    status.is_ok_and(|status| status.success())
}

fn start_apart(program: &Path, file: Option<&Path>) -> io::Result<()> {
    let mut apart = Command::new(program);
    apart.args(file).env(STAYS, "1");
    apart
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        apart.pre_exec(|| match libc::setsid() {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    apart.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bundle_leaves_the_terminal() {
        let inside = Path::new("/Applications/MD Viewer.app/Contents/MacOS/mdv");
        assert_eq!(bundle_of(inside), Some(Path::new("/Applications/MD Viewer.app")));
        assert_eq!(bundle_of(Path::new("/code/md-viewer/target/debug/mdv")), None);
        assert_eq!(bundle_of(Path::new("/code/Contents/MacOS/mdv")), None);
    }
}
