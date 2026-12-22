//! Passwords, in the desktop's keyring and nowhere else.

use crate::APP_ID;
use futures_lite::future::block_on;
use henday_core::AccountId;
use henday_icloud::Password;
use std::collections::HashMap;

#[derive(Debug, thiserror::Error)]
#[error("The keyring couldn’t be used: {0}")]
pub struct Trouble(#[from] oo7::Error);

/// Somewhere passwords are safe. They're asked for off the window's thread:
/// it may wait for the reader to unlock it.
pub trait Secrets: Send + 'static {
    fn keep(&self, account: &AccountId, password: &Password) -> Result<(), Trouble>;
    fn find(&self, account: &AccountId) -> Result<Option<Password>, Trouble>;
    fn forget(&self, account: &AccountId) -> Result<(), Trouble>;
}

/// The Secret Service's, which GNOME Keyring and KWallet are, or inside
/// Flatpak a file only its Secret portal has the key to.
pub struct Keyring;

fn attributes(account: &AccountId) -> HashMap<&'static str, String> {
    HashMap::from([
        ("application", APP_ID.to_owned()),
        ("account", account.0.clone()),
    ])
}

async fn open() -> Result<oo7::Keyring, Trouble> {
    let keyring = oo7::Keyring::new().await?;
    if keyring.is_locked().await? {
        keyring.unlock().await?;
    }
    Ok(keyring)
}

impl Secrets for Keyring {
    fn keep(&self, account: &AccountId, password: &Password) -> Result<(), Trouble> {
        block_on(async {
            let attributes = attributes(account);
            let keyring = open().await?;
            keyring
                .create_item(
                    "Henday’s iCloud password",
                    &attributes,
                    password.reveal(),
                    true,
                )
                .await?;
            Ok(())
        })
    }

    fn find(&self, account: &AccountId) -> Result<Option<Password>, Trouble> {
        block_on(async {
            let keyring = open().await?;
            let items = keyring.search_items(&attributes(account)).await?;
            let Some(item) = items.first() else {
                return Ok(None);
            };
            if item.is_locked().await? {
                item.unlock().await?;
            }
            let secret = item.secret().await?;
            Ok(Some(Password::new(String::from_utf8_lossy(&secret))))
        })
    }

    fn forget(&self, account: &AccountId) -> Result<(), Trouble> {
        block_on(async { Ok(open().await?.delete(&attributes(account)).await?) })
    }
}
