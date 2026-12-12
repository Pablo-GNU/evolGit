//! Shared by the installer tests: a fake `wsl` and the directories around it.
#![allow(dead_code, clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use evolgit_agent_client::{AgentBundle, Installer};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!("evolgit-t5-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(
                std::thread::panicking(),
                "temporary directory cleanup: {error}"
            );
        }
    }
}

/// The fake `wsl`. `$1` is the state directory; the rest is what the installer
/// passed. The home has a space in its name on purpose.
pub const FAKE_WSL: &str = r#"state=$1; shift
if [ "$1" != "--distribution" ] || [ "$3" != "--exec" ]; then
  echo "unexpected wsl arguments: $*" >&2; exit 90
fi
distro=$2
shift 3
printf '%s\n' "$distro" >> "$state/distros.log"
printf '%s\n' "$1" >> "$state/calls.log"
printf '%s\n' "$*" >> "$state/args.log"
if [ "$distro" = "NoSuchDistro" ]; then
  printf 'No hay ninguna distribución con el nombre proporcionado.\r\nCódigo de error: Wsl/Service/WSL_E_DISTRO_NOT_FOUND\n' >&2
  exit 1
fi
export HOME="$state/home dir"
[ -e "$state/relative-home" ] && export HOME=relative/home
[ -e "$state/home-name" ] && export HOME="$state/$(cat "$state/home-name")"
if [ -e "$state/path-only-tools" ]; then
  # Like BusyBox without the GNU extras: no options for realpath, no -executable or -quit.
  case "$1:$2" in realpath:-*) echo "realpath: invalid option" >&2; exit 1;; esac
  case "$1 $* " in "find "*" -executable "*|"find "*" -quit "*) echo "find: unknown option" >&2; exit 1;; esac
fi
if [ "$1" = realpath ] && [ -e "$state/realpath-missing" ]; then
  echo "<3>WSL (1 - Relay) ERROR: CreateProcessCommon:818: execvpe(realpath) failed: No such file or directory" >&2
  exit 1
fi
if [ "$1" = find ] && [ -e "$state/race" ]; then
  # Something that is not ours appears just before the artifacts are deleted.
  case " $* " in *" -delete "*) touch "$2/late.txt";; esac
fi
if [ "$1" = find ] && [ -e "$state/find-fails" ]; then
  echo "find: cannot read the directory" >&2
  exit 1
fi
if [ -e "$state/hang" ]; then
  # "<program> <nth call of it> <seconds>": that call never returns.
  read -r hprog hnth hsecs < "$state/hang"
  if [ "$1" = "$hprog" ] && [ "$(grep -c -x -- "$1" "$state/calls.log")" = "$hnth" ]; then
    exec sleep "$hsecs"
  fi
fi
if [ -e "$state/gate" ]; then
  # "<program> <text>": a call of <program> whose arguments contain <text> says
  # so (`reached`) and waits there until `release` exists.
  read -r gprog gtext < "$state/gate"
  case "$1:$*" in
    "$gprog:"*"$gtext"*)
      touch "$state/reached"
      while [ ! -e "$state/release" ]; do sleep 0.01; done;;
  esac
fi
if [ "$1" = sync ] && [ -e "$state/fail-sync" ]; then
  echo "sync: cannot sync" >&2
  exit 1
fi
if [ "$1" = sync ]; then
  # A real flush depends on the disk, and the deadlines here are short.
  exit 0
fi
if [ -e "$state/fail-$1" ]; then
  # `fail-<program>`: every call of that program fails and says so.
  echo "$1: it failed" >&2
  exit 1
fi
if [ "$1" = sha256sum ] && [ -e "$state/sha256sum-missing" ]; then
  echo "<3>WSL (1 - Relay) ERROR: CreateProcessCommon:818: execvpe(sha256sum) failed: No such file or directory" >&2
  exit 1
fi
if [ "$1" = sha256sum ] && [ -e "$state/sha256sum-silent" ]; then
  exit 0
fi
if [ "$1" = dd ] && [ -e "$state/interrupt" ]; then
  head -c 10 > "${2#of=}"
  echo "wsl: connection reset" >&2
  exit 1
fi
if [ "$1" = dd ] && [ -e "$state/corrupt" ]; then
  { cat; printf x; } > "${2#of=}"
  exit 0
fi
exec "$@"
"#;

pub struct Fixture {
    pub dir: TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = TempDir::new();
        fs::create_dir(dir.path("state")).unwrap();
        fs::create_dir(dir.path("state/home dir")).unwrap();
        fs::write(dir.path("fake-wsl.sh"), FAKE_WSL).unwrap();
        Self { dir }
    }

    pub fn state(&self) -> PathBuf {
        self.dir.path("state")
    }

    pub fn home(&self) -> PathBuf {
        self.state().join("home dir")
    }

    pub fn agents(&self) -> PathBuf {
        self.home().join(".local/share/evolgit/agent")
    }

    pub fn installer(&self, distro: &str, version: &str) -> Installer {
        Installer::via(
            "/bin/sh",
            [self.dir.path("fake-wsl.sh"), self.state()],
            distro,
            version,
        )
    }

    /// A bundled "agent": a shell script that answers `hello` with the given
    /// protocol version. `tag` makes two builds differ; `padding` makes it big
    /// enough to fill a pipe.
    pub fn bundle(&self, name: &str, protocol: u32, tag: &str, padding: usize) -> AgentBundle {
        let script = format!(
            "#!/bin/sh\n# build {tag}\nread -r line\nid=$(printf '%s' \"$line\" | sed 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/')\nprintf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"agentVersion\":\"0.1.0\",\"protocolVersion\":{protocol}}}}}\\n' \"$id\"\nwhile read -r _; do :; done\nexit 0\n# {}\n",
            "x".repeat(padding)
        );
        let path = self.dir.path(name);
        fs::write(&path, script).unwrap();
        AgentBundle::open(path).unwrap()
    }

    pub fn switch(&self, name: &str) {
        fs::write(self.state().join(name), "").unwrap();
    }

    pub fn switch_off(&self, name: &str) {
        fs::remove_file(self.state().join(name)).unwrap();
    }

    pub fn log(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.state().join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn calls(&self) -> Vec<String> {
        self.log("calls.log")
    }

    pub fn forget_calls(&self) {
        let _ = fs::remove_file(self.state().join("calls.log"));
    }

    pub fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}
