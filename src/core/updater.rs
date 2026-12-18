use crate::core::catalog::find_by_winget_id;
use crate::core::installer::{detect_header_columns, slice_col};
use crate::core::winapi::hidden_tokio_cmd;
use std::sync::Arc;
use tokio::sync::{Semaphore, mpsc};

#[derive(Debug, Clone)]
pub struct AppUpdate {
    pub name: String,
    pub id: String,
    pub current_version: String,
    pub available_version: String,
    pub catalog_id: Option<&'static str>,
    pub selected: bool,
    pub status: UpdateItemStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateItemStatus {
    Available,
    Updating,
    Updated,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct UpdateProgressEvent {
    pub id: String,
    pub status: UpdateItemStatus,
}

/// Checks for outdated applications using Winget's fast local-to-remote upgrade diff.
pub async fn check_for_updates() -> Result<Vec<AppUpdate>, String> {
    let output = hidden_tokio_cmd("winget")
        .args([
            "upgrade",
            "--source",
            "winget",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .output()
        .await
        .map_err(|e| format!("Winget is not available: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut updates = parse_winget_upgrade_table(&stdout);

    for upd in &mut updates {
        upd.catalog_id = find_by_winget_id(&upd.id).map(|c| c.id);
    }

    Ok(updates)
}

fn parse_winget_upgrade_table(raw: &str) -> Vec<AppUpdate> {
    let lines: Vec<&str> = raw
        .lines()
        .map(|l| l.split('\r').last().unwrap_or(l))
        .collect();

    let Some(sep_idx) = lines.iter().position(|l| {
        let t = l.trim();
        t.len() >= 20 && t.chars().all(|c| c == '-')
    }) else {
        return Vec::new();
    };
    if sep_idx == 0 {
        return Vec::new();
    }

    let header = lines[sep_idx - 1];
    let cols = detect_header_columns(header);
    if cols.len() < 4 {
        return Vec::new();
    }

    let mut items = Vec::new();
    for line in &lines[sep_idx + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Stop at summary footer ("N upgrades available." / "N atualizações disponíveis.")
        if trimmed
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
            && !trimmed.contains('.')
            && trimmed.split_whitespace().count() <= 6
        {
            break;
        }
        if trimmed.starts_with("The following") || trimmed.starts_with("Os seguintes") {
            break;
        }

        let name = slice_col(line, cols[0], Some(cols[1]));
        let id = slice_col(line, cols[1], Some(cols[2]));
        let current = slice_col(line, cols[2], Some(cols[3]));
        let available = slice_col(line, cols[3], cols.get(4).copied());

        if name.is_empty() || id.is_empty() || available.is_empty() || current == available {
            continue;
        }
        if id.contains(' ') {
            continue;
        }

        items.push(AppUpdate {
            name,
            id,
            current_version: current,
            available_version: available,
            catalog_id: None,
            selected: true,
            status: UpdateItemStatus::Available,
        });
    }

    items
}

/// Updates selected apps. WinGet is serialized internally, so two workers max.
pub async fn run_updates_batch(
    ids: Vec<String>,
    max_concurrent: usize,
    tx: mpsc::UnboundedSender<UpdateProgressEvent>,
) {
    let sem = Arc::new(Semaphore::new(max_concurrent.clamp(1, 2)));
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    let mut handles = Vec::with_capacity(ids.len());

    for id in ids {
        let sem = Arc::clone(&sem);
        let gate = Arc::clone(&gate);
        let tx = tx.clone();
        handles.push(tokio::spawn(async move {
            let _permit = match sem.acquire_owned().await {
                Ok(p) => p,
                Err(_) => return,
            };
            let _ = tx.send(UpdateProgressEvent {
                id: id.clone(),
                status: UpdateItemStatus::Updating,
            });

            let status = {
                let _gate = gate.lock().await;
                upgrade_with_retry(&id).await
            };

            let _ = tx.send(UpdateProgressEvent { id, status });
        }));
    }

    for h in handles {
        let _ = h.await;
    }
}

async fn upgrade_with_retry(id: &str) -> UpdateItemStatus {
    for attempt in 0..2 {
        match winget_upgrade_once(id).await {
            Ok(()) => return UpdateItemStatus::Updated,
            Err(msg) => {
                if attempt == 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                } else {
                    return UpdateItemStatus::Failed(msg);
                }
            }
        }
    }
    UpdateItemStatus::Failed("winget upgrade failed".into())
}

fn upgrade_exit_ok(code: i64) -> bool {
    // success, reboot required, already installed, no applicable update
    matches!(code as u32, 0 | 3010 | 1641 | 0x8A15_002B | 0x8A15_0014)
}

async fn winget_upgrade_once(id: &str) -> Result<(), String> {
    let output = hidden_tokio_cmd("winget")
        .args([
            "upgrade",
            "--id",
            id,
            "-e",
            "--silent",
            "--source",
            "winget",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .output()
        .await
        .map_err(|e| format!("winget launch failed: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let code = output.status.code().unwrap_or(-1) as i64;
    let lower = format!("{stdout}\n{stderr}").to_lowercase();

    if upgrade_exit_ok(code)
        || lower.contains("no applicable update")
        || lower.contains("nenhuma atualizacao aplicavel")
        || lower.contains("nenhuma atualização aplicável")
        || lower.contains("no available upgrade")
    {
        return Ok(());
    }

    let pick = |text: &str| {
        text.trim()
            .lines()
            .rev()
            .map(|l| l.trim())
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let mut msg = pick(&stderr);
    if msg.is_empty() {
        msg = pick(&stdout);
    }
    if msg.len() > 160 {
        msg.truncate(157);
        msg.push_str("...");
    }
    Err(if msg.is_empty() {
        format!("winget exit code {code}")
    } else {
        msg
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_winget_upgrade_table_en_and_pt() {
        let sample_pt = "\
Nome                     ID                       Versão   Disponível Origem\r\n\
--------------------------------------------------------------------------------\r\n\
7-Zip 24.08 (x64)        7zip.7zip                24.08    24.09      winget\r\n\
Visual Studio Code       Microsoft.VisualStudioCode 1.94.0 1.95.2     winget\r\n\
2 atualizações disponíveis.\r\n";

        let parsed = parse_winget_upgrade_table(sample_pt);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "7zip.7zip");
        assert_eq!(parsed[0].current_version, "24.08");
        assert_eq!(parsed[0].available_version, "24.09");
        assert_eq!(parsed[1].name, "Visual Studio Code");
    }
}
