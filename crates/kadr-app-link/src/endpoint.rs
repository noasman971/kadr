//! Where the app listens (a name only the current user's programs use), and
//! where the secret it proves itself with lives (decision record 0071).

use std::io;
use std::path::{Path, PathBuf};

/// Where the open app listens for `kadr-mcp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAddress {
    /// A Windows named pipe, `\\.\pipe\kadr-app-<user>`.
    NamedPipe(String),
    /// A Unix socket file.
    UnixSocket(PathBuf),
}

/// Where the app listens, and the file holding the secret it proves itself
/// with: `kadr-mcp` sends nothing to a program that cannot prove it knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEndpoint {
    /// Where the app listens.
    pub address: LinkAddress,
    /// The file holding the link's key ([`link_key_file`]). The app creates it
    /// if needed; `kadr-mcp` only reads it.
    pub key_file: PathBuf,
}

/// The variable naming another address, for tests and for running two apps side
/// by side while developing: a pipe name on Windows, a socket path elsewhere.
pub const ADDRESS_OVERRIDE_VARIABLE: &str = "KADR_APP_LINK_ADDRESS";

/// The folder of the desktop app's own data on this computer: the app's
/// identifier, as its local data folder is named.
const APP_DATA_FOLDER_NAME: &str = "org.kadr.desktop";

/// The name of the file holding the link's key.
const KEY_FILE_NAME: &str = "claude-link.key";

/// The address of the current user's app.
pub fn link_address() -> LinkAddress {
    if let Ok(address) = std::env::var(ADDRESS_OVERRIDE_VARIABLE)
        && !address.trim().is_empty()
    {
        return address_from_text(address.trim());
    }
    default_address(&user_name())
}

/// The file holding the key the current user's app proves itself with: in
/// the app's folder of the user's local application data (on Windows
/// `%LOCALAPPDATA%\org.kadr.desktop\claude-link.key`), which other users
/// cannot read.
///
/// # Errors
///
/// When the user's data folder is unknown (no `LOCALAPPDATA` and no home
/// folder).
pub fn link_key_file() -> io::Result<PathBuf> {
    local_data_folder()
        .map(|folder| folder.join(APP_DATA_FOLDER_NAME).join(KEY_FILE_NAME))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "the user's application data folder is unknown, so the Kadr app's link key \
                 has no place",
            )
        })
}

/// The address and key file of the current user's app.
///
/// # Errors
///
/// When the key file has no place ([`link_key_file`]).
pub fn link_endpoint() -> io::Result<LinkEndpoint> {
    Ok(LinkEndpoint {
        address: link_address(),
        key_file: link_key_file()?,
    })
}

fn address_from_text(address: &str) -> LinkAddress {
    if cfg!(windows) {
        LinkAddress::NamedPipe(address.to_string())
    } else {
        LinkAddress::UnixSocket(PathBuf::from(address))
    }
}

/// The address for `user`: a named pipe on Windows; elsewhere a socket in the
/// user's runtime folder, or the temporary folder with the user's name.
fn default_address(user: &str) -> LinkAddress {
    let safe_user: String = user
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cfg!(windows) {
        return LinkAddress::NamedPipe(format!(r"\\.\pipe\kadr-app-{safe_user}"));
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(runtime_folder) if !runtime_folder.is_empty() => {
            LinkAddress::UnixSocket(PathBuf::from(runtime_folder).join("kadr-app.sock"))
        }
        _ => {
            LinkAddress::UnixSocket(std::env::temp_dir().join(format!("kadr-app-{safe_user}.sock")))
        }
    }
}

fn user_name() -> String {
    ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok().filter(|name| !name.is_empty()))
        .unwrap_or_else(|| "user".to_string())
}

/// The user's folder for application data kept on this computer
/// (`%LOCALAPPDATA%` on Windows, `~/Library/Application Support` on macOS,
/// `~/.local/share` elsewhere).
///
/// The app and `kadr-mcp` must find the same folder, and Claude Desktop starts
/// `kadr-mcp` with only a few environment variables: `LOCALAPPDATA` and the
/// home folder are among them, `XDG_DATA_HOME` is not, so it is not used.
fn local_data_folder() -> Option<PathBuf> {
    let home_folder = || std::env::home_dir().filter(|home| home.is_absolute());
    if cfg!(windows) {
        absolute_folder_in("LOCALAPPDATA")
            .or_else(|| home_folder().map(|home| home.join("AppData").join("Local")))
    } else if cfg!(target_os = "macos") {
        home_folder().map(|home| home.join("Library").join("Application Support"))
    } else {
        home_folder().map(|home| home.join(".local").join("share"))
    }
}

/// The folder named by the environment variable `variable`, if it is a full path.
fn absolute_folder_in(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|folder| Path::is_absolute(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_names_the_user_safely() {
        match default_address("Sam Dupont\\x") {
            LinkAddress::NamedPipe(name) => assert_eq!(name, r"\\.\pipe\kadr-app-Sam_Dupont_x"),
            LinkAddress::UnixSocket(path) => {
                let text = path.display().to_string();
                assert!(
                    text.ends_with("kadr-app.sock") || text.ends_with("kadr-app-Sam_Dupont_x.sock"),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn the_key_lives_in_the_apps_own_data_folder() {
        let key_file = link_key_file().unwrap();
        assert!(key_file.is_absolute(), "{}", key_file.display());
        assert!(
            key_file.ends_with(Path::new(APP_DATA_FOLDER_NAME).join(KEY_FILE_NAME)),
            "{}",
            key_file.display()
        );
    }
}
