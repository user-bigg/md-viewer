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
    "--format=%H%x00%at%x00%B%x00",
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
    let fields: Vec<&str> = output.split('\0').collect();
    let time = |index: usize| fields.get(index)?.parse::<i64>().ok();
    let starts = |index: usize| {
        let commit = fields[index].trim_start_matches('\n');
        let is_commit = commit.len() >= 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_commit && time(index + 1).is_some()
    };
    let mut versions = Vec::new();
    let mut index = 0;
    while index < fields.len() {
        if !starts(index) {
            index += 1;
            continue;
        }
        let (commit, message) = (index, index + 2);
        index = (message + 1).min(fields.len());
        let mut file = "";
        while index < fields.len() && !starts(index) {
            let name = fields[index].trim_start_matches('\n');
            if !name.is_empty() {
                file = name;
            }
            index += 1;
        }
        if let (Some(time), Some(message)) = (time(commit + 1), fields.get(message))
            && !file.is_empty()
        {
            versions.push(Version {
                commit: fields[commit].trim_start_matches('\n').to_owned(),
                time,
                message: message.trim().to_owned(),
                file: file.to_owned(),
            });
        }
    }
    versions
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn reads_records() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let log = format!("{a}\x0017\0one\n\nmore\n\0\0\ndocs/a b.md\0{b}\x005\0\0\0\nold.md\0");
        let versions = parse(&log);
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
        fs::write(&path, format!("{body}three\n")).unwrap();
        commit("odd \u{1}x\u{2}7\u{2} message");

        let versions = versions(&path);
        let titles: Vec<&str> = versions.iter().map(Version::title).collect();
        assert_eq!(titles, ["first", "second", "", "odd \u{1}x\u{2}7\u{2} message"]);
        assert_eq!(versions[0].file, "old.md");
        assert!(text(&path, &versions[0]).unwrap().ends_with("one\n"));
        assert!(text(&path, &versions[2]).unwrap().ends_with("two\n"));
        run(&["config", "log.showSignature", "true"]);
        run(&["config", "diff.relative", "true"]);
        run(&["config", "log.showRoot", "false"]);
        run(&["checkout", "-q", "-b", "side"]);
        fs::write(&path, format!("side\n{body}three\n")).unwrap();
        commit("on a branch");
        run(&["checkout", "-q", "-"]);
        fs::write(&path, format!("{body}three\nmain\n")).unwrap();
        commit("on the main line");
        run(&["merge", "-q", "--no-edit", "side"]);
        let merged = super::versions(&path);
        assert_eq!(merged.len(), 6, "a merge is one step, whatever the settings are");
        let last = text(&path, &merged[5]).unwrap();
        assert_eq!(last, fs::read_to_string(&path).unwrap());
        fs::write(folder.join("untracked.md"), "x").unwrap();
        assert!(super::versions(&folder.join("untracked.md")).is_empty());
        assert!(super::versions(&env::temp_dir().join("nowhere.md")).is_empty());
        fs::remove_dir_all(&folder).unwrap();
        assert!(is_same_text("\u{feff}a\r\nb", "a\nb"));
    }
}
