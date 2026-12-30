//! Logins held until the plugins have said whether the player may come in.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::oneshot;

/// What became of a login that was held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Denied(String),
    /// These plugins never answered.
    Silent(Vec<String>),
}

struct Held {
    /// The plugins still to answer.
    waiting: Vec<String>,
    told: oneshot::Sender<Verdict>,
}

#[derive(Default)]
pub struct Logins {
    next: AtomicI32,
    held: Mutex<HashMap<i32, Held>>,
}

/// One login being held.
pub struct Login {
    logins: Arc<Logins>,
    pub id: i32,
    told: oneshot::Receiver<Verdict>,
}

impl Drop for Login {
    fn drop(&mut self) {
        self.logins.held().remove(&self.id);
    }
}

impl Login {
    /// Waits for every plugin to answer, one to turn the player away, or the time to run out.
    pub async fn verdict(mut self, within: Duration) -> Verdict {
        match tokio::time::timeout(within, &mut self.told).await {
            Ok(Ok(verdict)) => verdict,
            _ => Verdict::Silent(self.logins.held().get(&self.id).map(|h| h.waiting.clone()).unwrap_or_default()),
        }
    }
}

impl Logins {
    fn held(&self) -> MutexGuard<'_, HashMap<i32, Held>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Holds a login for `plugins` to answer. To be called before they are asked, as they may
    /// answer at once.
    pub fn hold(self: &Arc<Self>, plugins: Vec<String>) -> Login {
        let id = (self.next.fetch_add(1, Ordering::Relaxed) & i32::MAX).max(1);
        let (told, hears) = oneshot::channel();
        self.held().insert(id, Held { waiting: plugins, told });
        Login { logins: self.clone(), id, told: hears }
    }

    /// A plugin's answer: `Err` turns the player away, with why.
    pub fn answer(&self, plugin: &str, id: i32, answer: Result<(), String>) {
        let mut held = self.held();
        let Some(login) = held.get_mut(&id).filter(|h| h.waiting.iter().any(|p| p == plugin)) else { return };
        login.waiting.retain(|p| p != plugin);
        let verdict = match answer {
            Err(why) => Verdict::Denied(why),
            Ok(()) if login.waiting.is_empty() => Verdict::Allowed,
            Ok(()) => return,
        };
        if let Some(login) = held.remove(&id) {
            let _ = login.told.send(verdict);
        }
    }

    /// The plugins are being loaded again: nobody is left to answer.
    pub fn clear(&self) {
        for (_, login) in self.held().drain() {
            let _ = login.told.send(Verdict::Silent(login.waiting));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_login_waits_for_every_plugin_or_the_first_no() {
        let logins = Arc::new(Logins::default());
        let two = || logins.hold(vec!["bans".to_owned(), "ranks".to_owned()]);
        let long = Duration::from_secs(5);
        let login = two();
        logins.answer("bans", login.id, Ok(()));
        logins.answer("bans", login.id, Ok(()));
        logins.answer("other", login.id, Err("no".to_owned()));
        assert_eq!(logins.held().len(), 1, "one is still to answer");
        logins.answer("ranks", login.id, Ok(()));
        assert_eq!(login.verdict(long).await, Verdict::Allowed);
        let login = two();
        logins.answer("ranks", login.id, Err("§cBanned\nfor good".to_owned()));
        logins.answer("bans", login.id, Ok(()));
        assert_eq!(login.verdict(long).await, Verdict::Denied("§cBanned\nfor good".to_owned()));
        let login = two();
        logins.answer("bans", login.id, Ok(()));
        assert_eq!(login.verdict(Duration::from_millis(20)).await, Verdict::Silent(vec!["ranks".to_owned()]));
        let login = two();
        logins.clear();
        assert!(matches!(login.verdict(long).await, Verdict::Silent(_)));
        assert!(logins.held().is_empty());
    }
}
