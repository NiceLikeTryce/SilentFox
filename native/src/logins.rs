use crate::{dialogs, Browser};
use native_windows_gui as nwg;
use ring::{
    aead, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    num::NonZeroU32,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
use zeroize::{Zeroize, Zeroizing};

type Secret = Zeroizing<String>;
const FILE_MAGIC: &[u8] = b"SFOXVAULT1";
const BACKUP_MAGIC: &[u8] = b"SFOXBACKUP1";
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const KEY_ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

#[derive(Serialize, Deserialize)]
pub(super) struct Login {
    pub origin: String,
    pub username: String,
    pub password: String,
}

impl Drop for Login {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

fn dpapi(bytes: &mut [u8], encrypt: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = unsafe {
        let allocated = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copied = Zeroizing::new(allocated.to_vec());
        allocated.zeroize();
        LocalFree(output.pbData.cast());
        copied
    };
    Ok(result)
}

fn password_key(password: &str, salt: &[u8]) -> io::Result<aead::LessSafeKey> {
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        KEY_ROUNDS,
        salt,
        password.as_bytes(),
        &mut *key,
    );
    aead::UnboundKey::new(&aead::AES_256_GCM, key.as_ref())
        .map(aead::LessSafeKey::new)
        .map_err(|_| io::Error::other("Could not initialize encryption."))
}

fn seal(mut data: Zeroizing<Vec<u8>>, password: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    let rng = SystemRandom::new();
    let mut salt = [0; 16];
    let mut nonce = [0; 12];
    rng.fill(&mut salt)
        .and_then(|_| rng.fill(&mut nonce))
        .map_err(|_| io::Error::other("Could not obtain secure randomness."))?;
    password_key(password, &salt)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(BACKUP_MAGIC),
            &mut *data,
        )
        .map_err(|_| io::Error::other("Could not encrypt saved logins."))?;
    let mut output = Zeroizing::new(BACKUP_MAGIC.to_vec());
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&data);
    Ok(output)
}

fn unseal(data: &[u8], password: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    let payload = data
        .strip_prefix(BACKUP_MAGIC)
        .filter(|body| body.len() >= 44)
        .ok_or_else(|| io::Error::other("This is not a supported encrypted login backup."))?;
    let mut buffer = Zeroizing::new(payload[28..].to_vec());
    let nonce = aead::Nonce::try_assume_unique_for_key(&payload[16..28]).unwrap();
    let length = password_key(password, &payload[..16])?
        .open_in_place(nonce, aead::Aad::from(BACKUP_MAGIC), &mut buffer)
        .map_err(|_| io::Error::other("Wrong password or damaged encrypted data."))?
        .len();
    buffer.truncate(length);
    Ok(buffer)
}

fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("The encrypted login file is too large."));
    }
    Ok(bytes)
}

fn atomic(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("The encrypted login file is too large."));
    }
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    let result = if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|error| error.error)
}

fn origin(address: &str) -> Result<String, &'static str> {
    let url = silentfox::destination(address, None)?;
    Ok(url.origin().ascii_serialization())
}

fn entries(data: &[u8]) -> io::Result<Vec<Login>> {
    let logins: Vec<Login> = serde_json::from_slice(data)?;
    if logins.len() > 4096
        || logins.iter().any(|entry| {
            origin(&entry.origin).as_deref() != Ok(entry.origin.as_str())
                || entry.username.len() > 4096
                || entry.password.is_empty()
                || entry.password.len() > 4096
        })
    {
        return Err(io::Error::other("Invalid saved login data."));
    }
    Ok(logins)
}

struct Vault {
    path: PathBuf,
    _lock: fs::File,
    logins: Vec<Login>,
    primary: Option<Secret>,
}

impl Vault {
    fn open(owner: &nwg::Window, dir: &Path) -> io::Result<Option<Self>> {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("silentfox-logins.lock"))?;
        lock.try_lock()
            .map_err(|_| io::Error::other("Saved passwords are open in another window."))?;
        let path = dir.join("silentfox-logins.bin");
        let mut vault = Self {
            path,
            _lock: lock,
            logins: Vec::new(),
            primary: None,
        };
        let bytes = match read_file(&vault.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Some(vault)),
            Err(error) => return Err(error),
        };
        let (mode, data) = bytes
            .strip_prefix(FILE_MAGIC)
            .and_then(|bytes| bytes.split_first())
            .ok_or_else(|| io::Error::other("Unknown encrypted login format."))?;
        let mut encrypted = data.to_vec();
        let recovered = dpapi(&mut encrypted, false)?;
        vault.logins = match mode {
            0 => entries(&recovered)?,
            1 => {
                let Some(pass) = dialogs::secret(
                    owner,
                    "Unlock saved passwords",
                    "Primary Password",
                    "Unlock",
                    false,
                )
                .map_err(io::Error::other)?
                else {
                    return Ok(None);
                };
                let login_data = entries(&unseal(&recovered, &pass)?)?;
                vault.primary = Some(pass);
                login_data
            }
            _ => return Err(io::Error::other("Unknown encrypted login format.")),
        };
        Ok(Some(vault))
    }

    fn save(&self) -> io::Result<()> {
        let plaintext = Zeroizing::new(serde_json::to_vec(&self.logins)?);
        let mut material = if let Some(password) = &self.primary {
            seal(plaintext, password)?
        } else {
            plaintext
        };
        let encrypted = dpapi(&mut material, true)?;
        let mut stored = FILE_MAGIC.to_vec();
        stored.push(u8::from(self.primary.is_some()));
        stored.extend_from_slice(&encrypted);
        atomic(&self.path, &stored, true)
    }
}

fn ask_primary(owner: &nwg::Window, title: &str, allow_empty: bool) -> io::Result<Option<Secret>> {
    let Some(first) = dialogs::secret(
        owner,
        title,
        "At least 12 characters",
        "Continue",
        allow_empty,
    )
    .map_err(io::Error::other)?
    else {
        return Ok(None);
    };
    if first.is_empty() && allow_empty {
        return Ok(Some(first));
    }
    if first.chars().count() < 12 {
        return Err(io::Error::other("Use at least 12 characters."));
    }
    let second = dialogs::secret(owner, title, "Repeat the password", "Confirm", false)
        .map_err(io::Error::other)?;
    match second {
        Some(check) if *check == *first => Ok(Some(first)),
        Some(_) => Err(io::Error::other("The passwords did not match.")),
        None => Ok(None),
    }
}

fn edit(app: &Browser, existing: Option<&Login>) -> io::Result<Option<Login>> {
    let address = existing
        .map(|login| login.origin.clone())
        .unwrap_or_else(|| {
            app.current_web()
                .map(|web| web.state().0)
                .unwrap_or_default()
        });
    let Some(origin) = dialogs::text_entry(
        &app.window,
        "Website address",
        "https://example.com",
        &address,
        "Continue",
        origin,
    )
    .map_err(io::Error::other)?
    else {
        return Ok(None);
    };
    let Some(username) = dialogs::text_entry(
        &app.window,
        "Username",
        "Username or email address",
        existing.map_or("", |entry| entry.username.as_str()),
        "Continue",
        |name| {
            if name.len() > 4096 {
                Err("Username is too long.")
            } else {
                Ok(name.to_owned())
            }
        },
    )
    .map_err(io::Error::other)?
    else {
        return Ok(None);
    };
    let Some(password) = dialogs::secret(
        &app.window,
        "Password",
        if existing.is_some() {
            "Leave empty to keep the saved password"
        } else {
            "Password"
        },
        "Save",
        existing.is_some(),
    )
    .map_err(io::Error::other)?
    else {
        return Ok(None);
    };
    let password = if password.is_empty() {
        existing.unwrap().password.clone()
    } else {
        password.to_string()
    };
    Ok(Some(Login {
        origin,
        username,
        password,
    }))
}

fn backup_path(owner: &nwg::Window, save: bool) -> Result<Option<PathBuf>, nwg::NwgError> {
    let mut dialog = nwg::FileDialog::default();
    nwg::FileDialog::builder()
        .title(if save {
            "Export encrypted logins"
        } else {
            "Import encrypted logins"
        })
        .action(if save {
            nwg::FileDialogAction::Save
        } else {
            nwg::FileDialogAction::Open
        })
        .filters("SilentFox encrypted logins (*.sfoxvault)")
        .build(&mut dialog)?;
    if !dialog.run(Some(owner)) {
        return Ok(None);
    }
    dialog.get_selected_item().map(|file| {
        let path = PathBuf::from(file);
        Some(if save && path.extension().is_none() {
            path.with_extension("sfoxvault")
        } else {
            path
        })
    })
}

pub(super) fn show(app: &Browser) {
    if crate::private_window() {
        dialogs::info(
            &app.window,
            "Saved passwords",
            "Open the password manager in a regular window.",
        );
        return;
    }
    if let Err(error) = manage(app) {
        dialogs::info(&app.window, "Saved passwords", &error.to_string());
    }
}

fn manage(app: &Browser) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    let Some(mut vault) = Vault::open(&app.window, executable.parent().unwrap())? else {
        return Ok(());
    };
    while let Some(command) =
        dialogs::saved_logins(&app.window, &vault.logins).map_err(io::Error::other)?
    {
        use dialogs::VaultCommand::*;
        match command {
            Add => {
                if let Some(login) = edit(app, None)? {
                    if vault
                        .logins
                        .iter()
                        .any(|e| e.origin == login.origin && e.username == login.username)
                    {
                        dialogs::info(
                            &app.window,
                            "Saved passwords",
                            "This username already has a login for this website.",
                        );
                        continue;
                    }
                    vault.logins.push(login);
                    vault.save()?;
                }
            }
            Edit(index) => {
                if let Some(login) = edit(app, vault.logins.get(index))? {
                    if vault.logins.iter().enumerate().any(|(i, e)| {
                        i != index && e.origin == login.origin && e.username == login.username
                    }) {
                        dialogs::info(
                            &app.window,
                            "Saved passwords",
                            "This username already has a login for this website.",
                        );
                        continue;
                    }
                    vault.logins[index] = login;
                    vault.save()?;
                }
            }
            Delete(index) => {
                if dialogs::confirm(
                    &app.window,
                    "Remove saved login",
                    "Remove this saved login?",
                ) {
                    vault.logins.remove(index);
                    vault.save()?;
                }
            }
            Fill(index) => {
                let login = &vault.logins[index];
                let result = app
                    .current_web()
                    .ok_or("Open the login page in this tab.")
                    .and_then(|web| web.fill_login(login));
                match result {
                    Ok(()) => return Ok(()),
                    Err(error) => dialogs::info(&app.window, "Fill login", error),
                }
            }
            Primary => {
                if let Some(password) = ask_primary(
                    &app.window,
                    if vault.primary.is_some() {
                        "Change Primary Password (empty removes it)"
                    } else {
                        "Set a Primary Password"
                    },
                    vault.primary.is_some(),
                )? {
                    vault.primary = (!password.is_empty()).then_some(password);
                    vault.save()?;
                }
            }
            Export => {
                if let Some(path) = backup_path(&app.window, true).map_err(io::Error::other)? {
                    if let Some(password) = ask_primary(&app.window, "Encrypt backup", false)? {
                        let clear = Zeroizing::new(serde_json::to_vec(&vault.logins)?);
                        atomic(&path, &seal(clear, &password)?, false)?;
                    }
                }
            }
            Import => {
                if let Some(path) = backup_path(&app.window, false).map_err(io::Error::other)? {
                    let Some(pass) = dialogs::secret(
                        &app.window,
                        "Unlock backup",
                        "Backup password",
                        "Import",
                        false,
                    )
                    .map_err(io::Error::other)?
                    else {
                        continue;
                    };
                    for entry in entries(&unseal(&read_file(&path)?, &pass)?)? {
                        if !vault.logins.iter().any(|saved| {
                            saved.origin == entry.origin && saved.username == entry.username
                        }) {
                            vault.logins.push(entry);
                        }
                    }
                    vault.save()?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn encrypted_storage_and_backup_reject_tampering() {
    let password = "a strong test passphrase";
    let clear = b"not visible on disk";
    let encrypted = dpapi(&mut clear.to_vec(), true).unwrap();
    assert!(!encrypted.windows(clear.len()).any(|w| w == clear));
    assert_eq!(
        dpapi(&mut encrypted.to_vec(), false).unwrap().as_slice(),
        clear
    );
    let mut backup = seal(Zeroizing::new(clear.to_vec()), password).unwrap();
    assert_eq!(unseal(&backup, password).unwrap().as_slice(), clear);
    assert!(unseal(&backup, "a different passphrase").is_err());
    *backup.last_mut().unwrap() ^= 1;
    assert!(unseal(&backup, password).is_err());
}
