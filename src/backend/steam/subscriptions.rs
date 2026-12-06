use std::{path::PathBuf, process::Stdio, time::Duration};

use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

mod protocol;

use protocol::{APP_ID, Change, Outcome, RESPONSE_MARKER};

const SUPPORTED_PLATFORM: bool = cfg!(any(
    all(windows, any(target_arch = "x86", target_arch = "x86_64")),
    all(
        target_os = "linux",
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "aarch64"
        )
    ),
    all(
        target_os = "macos",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
));

pub(crate) async fn apply(changes: Vec<Change>) -> Vec<Outcome> {
    if changes.is_empty() {
        return Vec::new();
    }

    let message = match timeout(Duration::from_secs(75), apply_with_helper(&changes)).await {
        Ok(Ok(outcomes)) => return outcomes,
        Ok(Err(message)) => message,
        Err(_) => "The Steam Workshop helper timed out. Some changes may have reached Steam; retrying will check its current subscriptions first.".into(),
    };
    changes
        .into_iter()
        .map(|(id, _)| (id, Err(message.clone())))
        .collect()
}

async fn apply_with_helper(changes: &[Change]) -> Result<Vec<Outcome>, String> {
    let helper = helper_path()?;
    let payload = serde_json::to_vec(changes)
        .map_err(|error| format!("Could not encode Steam Workshop requests: {error}"))?;
    let app_id = APP_ID.to_string();
    let mut command = Command::new(helper);
    command
        .env("SteamAppId", &app_id)
        .env("SteamGameId", &app_id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let mut child = command.spawn().map_err(|error| {
        format!("Could not start the Steam Workshop helper. Install the matching helper and Valve Steamworks runtime beside the manager: {error}")
    })?;
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| "Could not open the Steam Workshop helper input.".to_string())?;
    let written = input.write_all(&payload).await;
    drop(input);
    let output = child
        .wait_with_output()
        .await
        .map_err(|error| format!("Could not read the Steam Workshop helper response: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "The Steam Workshop helper exited without confirming changes ({}). Check that the matching Valve Steamworks runtime is installed beside the manager.",
            output.status
        ));
    }
    written.map_err(|error| format!("Could not send the Steam Workshop requests: {error}"))?;

    decode_response(changes, &output.stdout)
}

fn helper_path() -> Result<PathBuf, String> {
    if !SUPPORTED_PLATFORM {
        return Err(
            "Steam Workshop subscription changes are not supported on this platform.".into(),
        );
    }
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not locate the Steam Workshop helper: {error}"))?;
    let name = if cfg!(windows) {
        "rimworld-workshop-steam.exe"
    } else {
        "rimworld-workshop-steam"
    };
    let runtime = if cfg!(all(windows, target_arch = "x86")) {
        "steam_api.dll"
    } else if cfg!(windows) {
        "steam_api64.dll"
    } else if cfg!(target_os = "macos") {
        "libsteam_api.dylib"
    } else {
        "libsteam_api.so"
    };
    match executable.with_file_name(runtime).try_exists() {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "Steam Workshop changes require {runtime} beside the manager and its Steam Workshop helper."
            ));
        }
        Err(error) => {
            return Err(format!(
                "Could not access the Valve Steamworks runtime ({runtime}): {error}"
            ));
        }
    }
    Ok(executable.with_file_name(name))
}

fn decode_response(changes: &[Change], stdout: &[u8]) -> Result<Vec<Outcome>, String> {
    let response = stdout
        .rsplit(|byte| *byte == b'\n')
        .find_map(|line| line.strip_prefix(RESPONSE_MARKER.as_bytes()))
        .ok_or_else(|| "The Steam Workshop helper returned no result.".to_string())?;
    let outcomes: Vec<Outcome> = serde_json::from_slice(response)
        .map_err(|error| format!("Could not decode the Steam Workshop helper response: {error}"))?;
    if outcomes.len() != changes.len()
        || !outcomes
            .iter()
            .zip(changes)
            .all(|(outcome, change)| outcome.0 == change.0)
    {
        return Err("The Steam Workshop helper response did not match the requested items.".into());
    }
    Ok(outcomes)
}

#[cfg(test)]
mod tests {
    use super::decode_response;

    #[test]
    fn preserves_mixed_outcomes_despite_steam_stdout() {
        let output = b"Steam diagnostic\r\nRIMWORLD_WORKSHOP_RESULT [[91,{\"Ok\":null}],[92,{\"Err\":\"Access denied\"}]]\r\n";
        assert_eq!(
            decode_response(&[(91, true), (92, false)], output).unwrap(),
            vec![(91, Ok(())), (92, Err("Access denied".into()))]
        );
    }

    #[test]
    fn rejects_outcomes_for_different_items() {
        let output = b"RIMWORLD_WORKSHOP_RESULT [[92,{\"Ok\":null}]]\n";
        assert_eq!(
            decode_response(&[(91, true)], output).unwrap_err(),
            "The Steam Workshop helper response did not match the requested items."
        );
    }
}
