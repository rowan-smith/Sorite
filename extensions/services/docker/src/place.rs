//! Where a connection leads: always an address on this computer, written
//! the way the Docker CLI takes it.

use std::path::{Path, PathBuf};

use ide_contracts::ContractError;

/// An address on this computer that was understood, not yet looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    Socket(PathBuf),
    /// The name of a Windows named pipe.
    Pipe(String),
}

fn unavailable(reason: String) -> ContractError {
    ContractError::Unavailable { reason }
}

impl Address {
    /// Read what a person typed or a context says.
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let text = text.trim();
        let invalid = |why: &str| Err(ContractError::invalid("the address", why));
        if let Some(path) = text.strip_prefix("unix://") {
            return Self::socket(path);
        }
        if let Some(pipe) = text.strip_prefix("npipe://") {
            return Self::pipe(pipe);
        }
        if text.starts_with(r"\\") {
            return Self::pipe(text);
        }
        if let Some((scheme, _)) = text.split_once("://") {
            return match scheme {
                "tcp" | "http" | "https" | "ssh" => Err(ContractError::Denied {
                    reason: "it leads over the network, which Sorite does not do yet".into(),
                    needs: None,
                }),
                _ => invalid("not a socket or a named pipe"),
            };
        }
        Self::socket(text)
    }

    fn socket(path: &str) -> Result<Self, ContractError> {
        if !path.starts_with('/') {
            return Err(ContractError::invalid(
                "the address",
                "a socket is given with its whole path",
            ));
        }
        Ok(Self::Socket(path.into()))
    }

    fn pipe(text: &str) -> Result<Self, ContractError> {
        let text = text.replace('\\', "/");
        let mut parts = text.trim_start_matches('/').split('/');
        let (host, word, name, more) = (parts.next(), parts.next(), parts.next(), parts.next());
        let plain = |n: &&str| {
            !n.is_empty()
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
        };
        match (host, word, name.filter(plain), more) {
            // A computer's name here would lead to that computer.
            (Some("."), Some(word), Some(name), None) if word.eq_ignore_ascii_case("pipe") => {
                Ok(Self::Pipe(name.to_owned()))
            }
            _ => Err(ContractError::invalid(
                "the address",
                "a named pipe on this computer looks like npipe:////./pipe/docker_engine",
            )),
        }
    }

    /// The engine's usual address on this system.
    pub fn usual() -> Self {
        if cfg!(windows) {
            Self::Pipe("docker_engine".into())
        } else {
            Self::Socket("/var/run/docker.sock".into())
        }
    }

    /// Where Docker Desktop listens for the person whose home this is.
    pub fn desktop(home: Option<&Path>) -> Result<Self, ContractError> {
        if cfg!(windows) {
            return Ok(Self::Pipe("dockerDesktopLinuxEngine".into()));
        }
        let home =
            home.ok_or_else(|| unavailable("your home folder is not known to Sorite".into()))?;
        let folder = if cfg!(target_os = "macos") {
            "run"
        } else {
            "desktop"
        };
        Ok(Self::Socket(
            home.join(".docker").join(folder).join("docker.sock"),
        ))
    }

    /// The address as the CLI takes it, after looking at what is there. A
    /// socket is named by its real path, so that a link that points to
    /// another one later is noticed. Nothing is contacted.
    pub fn locate(&self, home: Option<&Path>) -> Result<String, ContractError> {
        match self {
            Self::Pipe(name) if cfg!(windows) => Ok(format!("npipe:////./pipe/{name}")),
            Self::Socket(path) if cfg!(unix) => socket(path, home),
            Self::Pipe(_) => Err(unavailable("named pipes are for Windows".into())),
            Self::Socket(_) => Err(unavailable(
                "on Windows a Docker engine has a named pipe, not a socket".into(),
            )),
        }
    }
}

#[cfg(unix)]
fn socket(path: &Path, home: Option<&Path>) -> Result<String, ContractError> {
    use std::io::ErrorKind;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let shown = path.display();
    let failed = |e: std::io::Error| {
        unavailable(match e.kind() {
            ErrorKind::NotFound => {
                format!("nothing is at {shown}: Docker is not running here, or listens elsewhere")
            }
            ErrorKind::PermissionDenied => format!("you may not look at {shown}"),
            _ => format!("{shown} could not be looked at: {e}"),
        })
    };
    let real = path.canonicalize().map_err(failed)?;
    let meta = std::fs::metadata(&real).map_err(failed)?;
    if !meta.file_type().is_socket() {
        return Err(unavailable(format!("{shown} is not a socket")));
    }
    // Somebody else's socket would be told everything Sorite asks, and
    // could answer anything.
    let me = home
        .and_then(|h| std::fs::metadata(h).ok())
        .map(|m| m.uid());
    if meta.uid() != 0 && Some(meta.uid()) != me {
        return Err(ContractError::Denied {
            reason: format!("{shown} belongs to another user of this computer"),
            needs: None,
        });
    }
    // Nor may somebody else put another one there.
    let folder = real.parent().unwrap_or(Path::new("/"));
    let mode = std::fs::metadata(folder).map_err(failed)?.mode();
    if mode & 0o002 != 0 && mode & 0o1000 == 0 {
        return Err(ContractError::Denied {
            reason: format!(
                "everybody on this computer can replace what is in {}",
                folder.display()
            ),
            needs: None,
        });
    }
    real.to_str()
        .map(|p| format!("unix://{p}"))
        .ok_or_else(|| unavailable(format!("the path {shown} is not text")))
}

#[cfg(not(unix))]
fn socket(_: &Path, _: Option<&Path>) -> Result<String, ContractError> {
    Err(ContractError::Unsupported)
}

/// The name of a context, as Docker allows them. It is an argument, so it
/// never looks like an option.
pub fn context_name(name: &str) -> Result<&str, ContractError> {
    let good = name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c));
    good.then_some(name)
        .ok_or_else(|| ContractError::invalid("the context", "not a name Docker gives a context"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_places_on_this_computer_are_understood() {
        let socket = |p: &str| Ok(Address::Socket(p.into()));
        let pipe = |p: &str| Ok(Address::Pipe(p.into()));
        assert_eq!(
            Address::parse(" /run/docker.sock "),
            socket("/run/docker.sock")
        );
        assert_eq!(Address::parse("unix:///a b.sock"), socket("/a b.sock"));
        assert_eq!(
            Address::parse("npipe:////./pipe/docker_engine"),
            pipe("docker_engine")
        );
        assert_eq!(Address::parse(r"\\.\pipe\my-engine"), pipe("my-engine"));
        for network in ["tcp://127.0.0.1:2375", "ssh://me@there", "https://there"] {
            let refused = Address::parse(network);
            assert!(
                matches!(refused, Err(ContractError::Denied { .. })),
                "{network}: {refused:?}"
            );
        }
        for wrong in [
            "",
            "docker.sock",
            "unix://docker.sock",
            "fd://3",
            "npipe:////there/pipe/docker_engine",
            r"\\there\pipe\docker_engine",
            "npipe:////./pipe/a/b",
            "npipe:////./pipe/",
            "npipe:////./pipe/a%b",
        ] {
            let refused = Address::parse(wrong);
            assert!(
                matches!(refused, Err(ContractError::Invalid { .. })),
                "{wrong}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_context_name_is_never_an_option() {
        for good in ["default", "desktop-linux", "a.b_c+1"] {
            assert_eq!(context_name(good), Ok(good));
        }
        for wrong in ["", "-H", "--format", "a b", "a/b", "ü", "a\nb"] {
            assert!(context_name(wrong).is_err(), "{wrong}");
        }
    }

    #[cfg(unix)]
    mod sockets {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::os::unix::net::UnixListener;

        #[test]
        fn a_socket_is_named_by_its_real_path() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().canonicalize().unwrap();
            let (one, two, link) = (base.join("one"), base.join("two"), base.join("link"));
            let _one = UnixListener::bind(&one).unwrap();
            let _two = UnixListener::bind(&two).unwrap();
            symlink(&one, &link).unwrap();
            let at = |p: &Path| Address::Socket(p.into()).locate(Some(&base));
            let named = |p: &Path| Ok(format!("unix://{}", p.display()));
            assert_eq!(at(&link), named(&one));
            std::fs::remove_file(&link).unwrap();
            symlink(&two, &link).unwrap();
            assert_eq!(at(&link), named(&two));
        }

        #[test]
        fn what_is_not_a_trustworthy_socket_is_refused() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().canonicalize().unwrap();
            let why = |p: &Path, home: Option<&Path>| {
                Address::Socket(p.into())
                    .locate(home)
                    .unwrap_err()
                    .to_string()
            };
            assert!(why(&base.join("none"), Some(&base)).contains("Docker is not running"));
            std::fs::write(base.join("file"), "").unwrap();
            assert!(why(&base.join("file"), Some(&base)).contains("not a socket"));

            let shared = base.join("shared");
            std::fs::create_dir(&shared).unwrap();
            std::fs::set_permissions(&shared, PermissionsExt::from_mode(0o777)).unwrap();
            let _open = UnixListener::bind(shared.join("s")).unwrap();
            assert!(why(&shared.join("s"), Some(&base)).contains("replace"));

            // Without the home folder nobody but the system is trusted.
            let mine = base.join("mine");
            let _mine = UnixListener::bind(&mine).unwrap();
            use std::os::unix::fs::MetadataExt;
            if std::fs::metadata(&mine).unwrap().uid() != 0 {
                assert!(why(&mine, None).contains("another user"));
            }
        }

        #[test]
        fn docker_desktop_is_looked_for_in_the_home_folder() {
            let dir = tempfile::tempdir().unwrap();
            let Ok(Address::Socket(path)) = Address::desktop(Some(dir.path())) else {
                panic!("a socket");
            };
            assert!(path.starts_with(dir.path().join(".docker")));
            assert!(Address::desktop(None).is_err());
        }
    }
}
