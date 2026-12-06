use std::io::{self, Write};

#[path = "../backend/steam/subscriptions/protocol.rs"]
mod protocol;

use protocol::{APP_ID, Change, Outcome, RESPONSE_MARKER};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let changes: Vec<Change> = serde_json::from_reader(io::stdin().lock())?;
    let outcomes = if changes.is_empty() {
        Vec::new()
    } else {
        native::run(&changes, APP_ID).unwrap_or_else(|error| {
            changes
                .iter()
                .map(|&(id, _)| (id, Err(error.clone())))
                .collect()
        })
    };
    let mut out = io::stdout().lock();
    writeln!(out)?;
    out.write_all(RESPONSE_MARKER.as_bytes())?;
    serde_json::to_writer(&mut out, &outcomes)?;
    writeln!(out)?;
    Ok(())
}

#[cfg(any(
    all(windows, any(target_arch = "x86", target_arch = "x86_64")),
    all(
        target_os = "linux",
        any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(
        target_os = "macos",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
))]
mod native {
    use std::{
        collections::HashMap,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use steamworks::{AppId, Client, ItemState, PublishedFileId};

    use super::{Change, Outcome};

    const MAX_IN_FLIGHT: usize = 16;
    const MAX_CALLBACK_WAIT: Duration = Duration::from_secs(10);
    const MAX_OPERATION: Duration = Duration::from_secs(60);
    const CALLBACK_INTERVAL: Duration = Duration::from_millis(20);

    type Results = HashMap<u64, Result<(), String>>;

    pub(super) fn run(changes: &[Change], app_id: u32) -> Result<Vec<Outcome>, String> {
        let client = Client::init().map_err(|error| {
            format!("Could not connect to Steam for RimWorld. Start Steam as the same OS user and sign in to an account with RimWorld: {error}")
        })?;
        if client.utils().app_id() != AppId(app_id) {
            return Err("Steam did not initialize in RimWorld's App ID context.".into());
        }
        let user = client.user();
        if !user.logged_on() {
            return Err("Steam is offline. Sign in to Steam and bring it online before changing Workshop subscriptions.".into());
        }

        let ugc = client.ugc();
        let (pending, mut results) = plan(changes, |id| {
            ugc.item_state(id).contains(ItemState::SUBSCRIBED)
        });
        let deadline = Instant::now() + MAX_OPERATION;
        let mut unsent = "This Steam Workshop change was not sent before the operation deadline.";

        for batch in pending.chunks(MAX_IN_FLIGHT) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            if !user.logged_on() {
                unsent = "This Steam Workshop change was not sent because Steam went offline.";
                break;
            }
            let batch_deadline = deadline.min(now + MAX_CALLBACK_WAIT);
            let (sender, receiver) = mpsc::channel();
            for &(id, subscribe) in batch {
                let sender = sender.clone();
                let callback = move |result: Result<(), steamworks::SteamError>| {
                    let _ = sender.send((id, result.map_err(|error| error.to_string())));
                };
                if subscribe {
                    ugc.subscribe_item(PublishedFileId(id), callback);
                } else {
                    ugc.unsubscribe_item(PublishedFileId(id), callback);
                }
            }
            let mut awaiting = batch.len();
            while awaiting != 0 {
                client.run_callbacks();
                for (id, result) in receiver.try_iter() {
                    results.insert(id, result);
                    awaiting -= 1;
                }
                let remaining = batch_deadline.saturating_duration_since(Instant::now());
                if awaiting == 0 || remaining.is_zero() {
                    break;
                }
                thread::sleep(CALLBACK_INTERVAL.min(remaining));
            }
            if awaiting != 0 {
                for &(id, _) in batch {
                    results.entry(id).or_insert_with(|| {
                        Err("Steam did not confirm this request in time. It may already have taken effect.".into())
                    });
                }
                unsent = "This Steam Workshop change was not sent after earlier requests went unconfirmed.";
                break;
            }
        }

        Ok(changes
            .iter()
            .map(|&(id, _)| {
                let outcome = results
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| Err(unsent.into()));
                (id, outcome)
            })
            .collect())
    }

    fn plan(
        changes: &[Change],
        subscribed: impl Fn(PublishedFileId) -> bool,
    ) -> (Vec<Change>, Results) {
        let mut desired = HashMap::with_capacity(changes.len());
        for &(id, subscribe) in changes {
            let target = Some(subscribe);
            let entry = desired.entry(id).or_insert(target);
            if *entry != target {
                *entry = None;
            }
        }

        let mut pending = Vec::new();
        let mut results = HashMap::with_capacity(desired.len());
        for &(id, _) in changes {
            let Some(target) = desired.remove(&id) else {
                continue;
            };
            match target {
                _ if id == 0 => {
                    results.insert(id, Err("Invalid Steam Workshop item ID.".into()));
                }
                None => {
                    results.insert(
                        id,
                        Err("Conflicting Steam Workshop changes for this item.".into()),
                    );
                }
                Some(subscribe) if subscribed(PublishedFileId(id)) == subscribe => {
                    results.insert(id, Ok(()));
                }
                Some(subscribe) => pending.push((id, subscribe)),
            }
        }
        (pending, results)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_sends_changes_not_already_reflected_in_steam() {
            let current = [PublishedFileId(13), PublishedFileId(15)];
            let (pending, results) = plan(
                &[(13, true), (15, false), (17, true), (17, true), (19, false)],
                |id| current.contains(&id),
            );
            assert_eq!(
                (pending, results),
                (
                    vec![(15, false), (17, true)],
                    HashMap::from([(13, Ok(())), (19, Ok(()))]),
                ),
            );
        }

        #[test]
        fn conflicting_intents_are_not_sent() {
            let (pending, results) = plan(&[(19, false), (19, true), (19, false)], |_| false);
            assert_eq!(
                (pending, results),
                (
                    Vec::new(),
                    HashMap::from([(
                        19,
                        Err("Conflicting Steam Workshop changes for this item.".into()),
                    )]),
                ),
            );
        }
    }
}

#[cfg(not(any(
    all(windows, any(target_arch = "x86", target_arch = "x86_64")),
    all(
        target_os = "linux",
        any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(
        target_os = "macos",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
mod native {
    use super::{Change, Outcome};

    pub(super) fn run(_: &[Change], _: u32) -> Result<Vec<Outcome>, String> {
        Err("Steam Workshop subscription changes are not supported on this platform.".into())
    }
}
