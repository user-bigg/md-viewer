use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const PROGRAMS: [&str; 5] = [
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
    "/Library/Developer/CommandLineTools/usr/bin/git",
    "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    "/opt/local/bin/git",
];
const LOG: [&str; 10] = [
    "log",
    "--name-only",
    "--diff-filter=ACMRT",
    "-z",
    "--max-count=1000",
    "--first-parent",
    "--diff-merges=first-parent",
    "--no-show-signature",
    "--no-relative",
    "--format=%x01%H%x02%at%x02%B%x02",
];
const OPTIONS: [&str; 8] = [
    "--no-pager",
    "--literal-pathspecs",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "log.showRoot=true",
    "-c",
    "protocol.allow=never",
];
const RECORD: char = '\u{1}';
const FIELD: char = '\u{2}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub commit: String,
    pub time: i64,
    pub message: String,
    pub file: String,
}

impl Version {
    pub fn title(&self) -> &str {
        self.message.lines().next().unwrap_or_default().trim()
    }
}

pub fn versions(path: &Path) -> Vec<Version> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let log = |follows: bool| {
        let mut command = git(folder)?;
        command.args(LOG);
        if follows {
            command.arg("--follow");
        }
        command.arg("--").arg(PathBuf::from(".").join(name));
        run(command)
    };
    let output = log(true).or_else(|| log(false)).unwrap_or_default();
    let mut versions = parse(&String::from_utf8_lossy(&output));
    versions.reverse();
    versions
}

pub fn text(path: &Path, version: &Version) -> Option<String> {
    let mut command = git(path.parent()?)?;
    command.args(["cat-file", "blob"]);
    command.arg(format!("{}:{}", version.commit, version.file));
    let bytes = run(command)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn is_same_text(a: &str, b: &str) -> bool {
    let plain = |text: &str| text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    a == b || plain(a) == plain(b)
}

fn git(folder: &Path) -> Option<Command> {
    let program = PROGRAMS.iter().find(|program| Path::new(program).is_file())?;
    let mut command = Command::new(program);
    command
        .arg("-C")
        .arg(folder)
        .args(OPTIONS)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        if env::var_os(name).is_some() {
            command.env_remove(name);
        }
    }
    Some(command)
}

fn run(mut command: Command) -> Option<Vec<u8>> {
    let output = command.output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn parse(output: &str) -> Vec<Version> {
    let records = output.split(RECORD).skip(1);
    records
        .filter_map(|record| {
            let mut fields = record.split(FIELD);
            let commit = fields.next()?.to_owned();
            let time = fields.next()?.parse().ok()?;
            let message = fields.next()?.trim().to_owned();
            let file = fields.next()?.trim_matches(['\0', '\n']);
            let file = file.split('\0').next_back()?.to_owned();
            (!file.is_empty()).then_some(Version {
                commit,
                time,
                message,
                file,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn reads_records() {
        let log = "\u{1}aa\u{2}17\u{2}one\n\nmore\n\u{2}\0\ndocs/a b.md\0\u{1}bb\u{2}5\u{2}\u{2}\0\nold.md\0";
        let versions = parse(log);
        assert_eq!(versions.len(), 2);
        assert_eq!(
            (versions[0].title(), versions[0].file.as_str()),
            ("one", "docs/a b.md")
        );
        assert_eq!((versions[1].title(), versions[1].time), ("", 5));
        assert!(parse("").is_empty());
    }

    #[test]
    fn follows_a_file_through_its_names() {
        let folder = env::temp_dir().join(format!("mdv-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("docs")).unwrap();
        let run = |arguments: &[&str]| {
            let mut command = git(&folder).unwrap();
            command.env("GIT_CONFIG_GLOBAL", "/dev/null").args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ]);
            assert!(
                command.args(arguments).output().unwrap().status.success(),
                "{arguments:?}"
            );
        };
        run(&["init", "-q"]);
        let commit = |message: &str| {
            run(&["add", "-A"]);
            run(&["commit", "-q", "--allow-empty-message", "-m", message]);
        };
        let body = "a line that stays the same\n".repeat(8);
        fs::write(folder.join("old.md"), format!("{body}one\n")).unwrap();
        commit("first");
        fs::rename(folder.join("old.md"), folder.join("docs/[new] é.md")).unwrap();
        commit("second");
        let path = folder.join("docs/[new] é.md");
        fs::write(&path, format!("{body}two\n")).unwrap();
        commit("");
        fs::write(folder.join("other.md"), "other").unwrap();
        commit("not about this file");

        let versions = versions(&path);
        let titles: Vec<&str> = versions.iter().map(Version::title).collect();
        assert_eq!(titles, ["first", "second", ""]);
        assert_eq!(versions[0].file, "old.md");
        assert!(text(&path, &versions[0]).unwrap().ends_with("one\n"));
        assert!(text(&path, &versions[2]).unwrap().ends_with("two\n"));
        run(&["config", "log.showSignature", "true"]);
        run(&["config", "diff.relative", "true"]);
        run(&["config", "log.showRoot", "false"]);
        run(&["checkout", "-q", "-b", "side"]);
        fs::write(&path, format!("side\n{body}two\n")).unwrap();
        commit("on a branch");
        run(&["checkout", "-q", "-"]);
        fs::write(&path, format!("{body}two\nmain\n")).unwrap();
        commit("on the main line");
        run(&["merge", "-q", "--no-edit", "side"]);
        let merged = super::versions(&path);
        assert_eq!(merged.len(), 5, "a merge is one step, whatever the settings are");
        let last = text(&path, &merged[4]).unwrap();
        assert_eq!(last, fs::read_to_string(&path).unwrap());
        fs::write(folder.join("untracked.md"), "x").unwrap();
        assert!(super::versions(&folder.join("untracked.md")).is_empty());
        assert!(super::versions(&env::temp_dir().join("nowhere.md")).is_empty());
        fs::remove_dir_all(&folder).unwrap();
        assert!(is_same_text("\u{feff}a\r\nb", "a\nb"));
    }
}
