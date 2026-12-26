// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! History as git commits, by running the `git` the person has installed (`doc/server.md` §3,
//! Tier 2). Present only when the store's directory is inside a work tree.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use serde::Serialize;

pub(crate) struct Git {
    dir: PathBuf,
    /// `-c user.name=…` and `-c user.email=…` for what the repository does not set itself.
    identity: Vec<String>,
    /// How long one run of git may take.
    pub(crate) limit: Duration,
}

/// Longer than any hook somebody waits for at every commit, and short enough to wait for once.
const LIMIT: Duration = Duration::from_secs(30);

/// One commit that touched a document.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Version {
    pub rev: String,
    pub author: String,
    /// ISO 8601, as git writes it.
    pub date: String,
    pub subject: String,
    /// The document's path at that commit, relative to the top of the work tree.
    #[serde(skip)]
    pub path: String,
}

impl Git {
    /// `dir`'s work tree, or why there is none: it is in no repository, git is not installed, or
    /// git does not trust the directory's owner.
    pub(crate) fn find(dir: &Path) -> Result<Git, String> {
        let mut git = Git {
            dir: dir.to_owned(),
            identity: Vec::new(),
            limit: LIMIT,
        };
        let out = git.run(&["rev-parse", "--is-inside-work-tree"])?;
        if String::from_utf8_lossy(&out).trim() != "true" {
            return Err(format!("{} is not in a git work tree", dir.display()));
        }
        // A repository without an identity still gets its history, under this name.
        for (key, fallback) in [
            ("user.name", "grind serve"),
            ("user.email", "grind@localhost"),
        ] {
            if git.run(&["config", "--get", key]).is_err() {
                git.identity.push("-c".to_owned());
                git.identity.push(format!("{key}={fallback}"));
            }
        }
        Ok(git)
    }

    /// `dir`'s work tree, which is made in `dir` itself when it is in none.
    pub(crate) fn find_or_init(dir: &Path) -> Result<Git, String> {
        Git::find(dir).or_else(|_| {
            let git = Git {
                dir: dir.to_owned(),
                identity: Vec::new(),
                limit: LIMIT,
            };
            git.run(&["init", "-q", "-b", "main"])?;
            Git::find(dir)
        })
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let verb = args.first().unwrap_or(&"");
        // A document may be named `:(glob)*.fods`; as a pathspec that would be every document.
        let mut command = Command::new("git");
        (command.arg("--literal-pathspecs").arg("-C").arg(&self.dir))
            .args(&self.identity)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A group of its own, so that a hook can be stopped with the git that waits for it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|e| format!("git: {e}"))?;
        let (out, err) = (
            read_aside(child.stdout.take()),
            read_aside(child.stderr.take()),
        );
        let started = Instant::now();
        let too_long = || format!("git {verb}: stopped after {} s", self.limit.as_secs());
        let status = loop {
            match child.try_wait().map_err(|e| format!("git {verb}: {e}"))? {
                Some(status) => break status,
                None if started.elapsed() > self.limit => {
                    stop(&mut child);
                    return Err(too_long());
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        // Whatever a hook left running may hold the pipes open.
        let rest = |pipe: Receiver<Vec<u8>>| {
            pipe.recv_timeout(self.limit.saturating_sub(started.elapsed()))
                .map_err(|_| too_long())
        };
        if status.success() {
            rest(out)
        } else {
            let said = rest(err)?;
            Err(format!(
                "git {verb}: {}",
                String::from_utf8_lossy(&said).trim()
            ))
        }
    }

    /// Commit `paths` (relative to the store) as they are on disk now, and nothing else that
    /// happens to be staged. Nothing changed is no commit. `author` is `Name <email>`; without
    /// one the author is the committer, the server's own identity.
    pub(crate) fn commit(
        &self,
        paths: &[&str],
        message: &str,
        author: Option<&str>,
    ) -> Result<(), String> {
        let mut add = vec!["add", "-A", "--"];
        add.extend(paths);
        self.run(&add)?;
        let mut staged = vec!["diff", "--cached", "--name-only", "--"];
        staged.extend(paths);
        if self.run(&staged)?.is_empty() {
            return Ok(());
        }
        let author = author.map(|author| format!("--author={author}"));
        let mut commit = vec!["commit", "-q", "-m", message];
        commit.extend(author.as_deref());
        commit.push("--");
        commit.extend(paths);
        self.run(&commit).map(|_| ())
    }

    /// Every commit that touched `path`, newest first, following renames.
    pub(crate) fn log(&self, path: &str) -> Result<Vec<Version>, String> {
        // `git log` fails in a repository without a commit, where there is simply nothing to list.
        if self.run(&["rev-parse", "-q", "--verify", "HEAD"]).is_err() {
            return Ok(Vec::new());
        }
        let out = self.run(&[
            "log",
            "--follow",
            "--name-only",
            "--format=%x1e%H%x1f%an%x1f%aI%x1f%s",
            "--",
            path,
        ])?;
        let text = String::from_utf8_lossy(&out);
        Ok(text
            .split('\u{1e}')
            .filter_map(|record| {
                let (head, names) = record.split_once('\n')?;
                let mut fields = head.split('\u{1f}');
                Some(Version {
                    rev: fields.next()?.to_owned(),
                    author: fields.next()?.to_owned(),
                    date: fields.next()?.to_owned(),
                    subject: fields.next()?.to_owned(),
                    path: names.lines().find(|l| !l.is_empty())?.to_owned(),
                })
            })
            .collect())
    }

    /// The bytes of `path` (relative to the top of the work tree) at `rev`.
    pub(crate) fn show(&self, rev: &str, path: &str) -> Result<Vec<u8>, String> {
        self.run(&["show", &format!("{rev}:{path}")])
    }
}

/// All that comes out of `pipe`, read on a thread of its own so that neither pipe fills up.
fn read_aside(pipe: Option<impl std::io::Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (send, receive) = sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = send.send(bytes);
    });
    receive
}

/// End a git that takes too long, and its hooks. Asked to, git takes its lock on the index away,
/// which one that is killed leaves behind for every later commit to fail on.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        let ask = r#"kill -s TERM -- "-$1""#;
        let group = child.id().to_string();
        let _ = Command::new("sh")
            .args(["-c", ask, "sh", &group])
            .stderr(Stdio::null())
            .status();
        for _ in 0..200 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
