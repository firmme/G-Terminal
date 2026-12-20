//! Keep an editor snapshot until its contents have been acknowledged.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use tokio::{
    io::AsyncReadExt,
    time::{Duration, sleep},
};

async fn digest(path: &Path) -> anyhow::Result<[u8; 32]> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hash = Sha256::new();
    let mut block = vec![0; 65536];
    loop {
        let n = file.read(&mut block).await?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Ok(hash.finalize().into())
}

impl Files {
    /// Fetches a remote file into a scratch directory and opens it. In edit mode the
    /// copy is watched, and every save is sent back over the original.
    pub(super) fn open_remote(&mut self, target: RemoteTarget, edit: bool, ctx: &egui::Context) {
        if target.entry.directory {
            self.error = Some("目录不能打开；双击进入即可".into());
            return;
        }
        if (edit && target.entry.symlink) || !remote::safe_local_name(&target.entry.name) {
            self.error = Some("服务器返回了非法文件名".into());
            return;
        }
        let Some(dir) = scratch_dir(self.edits.len()) else {
            self.error = Some("无法创建临时目录".into());
            return;
        };
        let local = dir.join(&target.entry.name);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let result: Outcome = Arc::new(Mutex::new(None));
        if edit {
            self.edits.push(EditSession {
                stop: stop.clone(),
                result: result.clone(),
            });
        }
        let connection = self.connection.clone();
        let remote = target.path.clone();
        let state = self.simple("打开文件", None);
        let wake = wake(ctx);
        remote::runtime().spawn(async move {
            let fail = |state: &Outcome, message: String| {
                *state.locked() = Some(Err(message));
            };
            if let Err(e) = remote::fetch(&connection, &remote, &local).await {
                fail(&state, format!("{e:#}"));
                wake();
                return;
            }
            if stop.load(Ordering::Acquire) {
                return;
            }
            let mut stamp = save_stamp(&local);
            let mut acknowledged = if edit {
                match digest(&local).await {
                    Ok(hash) => hash,
                    Err(e) => {
                        fail(&state, e.to_string());
                        wake();
                        return;
                    }
                }
            } else {
                [0; 32]
            };
            let opened = if edit {
                edit_with(&local)
            } else {
                reveal(&local)
            };
            let watching = edit && opened.is_ok();
            *state.locked() = Some(opened.map(|_| {
                if edit {
                    "保存后自动回传".into()
                } else {
                    "已打开".into()
                }
            }));
            wake();
            if !watching {
                return;
            }
            let mut failures = 0u32;
            let mut verify_until = std::time::Instant::now() + Duration::from_secs(3);
            let snapshot = dir.join(format!("{}.snapshot", uuid::Uuid::new_v4()));
            while !stop.load(Ordering::Acquire) {
                sleep(Duration::from_secs(1 << failures.min(5))).await;
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let next = save_stamp(&local);
                let Some((_, modified)) = next else { continue };
                // Coarse timestamps can hide a same-size rewrite within a tick.
                if next == stamp
                    && (std::time::Instant::now() > verify_until
                        || !modified.is_multiple_of(1_000_000_000)
                        || digest(&local).await.ok() == Some(acknowledged))
                {
                    continue;
                }
                sleep(Duration::from_millis(700)).await;
                if save_stamp(&local) != next {
                    continue;
                }
                let upload: anyhow::Result<_> = async {
                    tokio::fs::copy(&local, &snapshot).await?;
                    let bytes = digest(&snapshot).await?;
                    anyhow::ensure!(
                        save_stamp(&local) == next && digest(&local).await? == bytes,
                        "编辑器仍在保存"
                    );
                    if bytes != acknowledged {
                        remote::put(&connection, &remote, &snapshot, acknowledged, &stop).await?;
                    }
                    Ok(bytes)
                }
                .await;
                let _ = tokio::fs::remove_file(&snapshot).await;
                *result.locked() = Some(match upload {
                    Ok(bytes) => {
                        stamp = next;
                        verify_until = std::time::Instant::now() + Duration::from_secs(3);
                        acknowledged = bytes;
                        failures = 0;
                        Ok(format!("已回传 {remote}"))
                    }
                    Err(e) => {
                        if e.is::<remote::EditConflict>() {
                            stop.store(true, Ordering::Release);
                        }
                        failures = failures.saturating_add(1);
                        Err(format!("回传失败：{e:#}。本机副本 {}", local.display()))
                    }
                });
                wake();
            }
            if failures == 0 && digest(&local).await.ok() == Some(acknowledged) {
                let _ = tokio::fs::remove_file(&local).await;
                let _ = tokio::fs::remove_dir(&dir).await;
            }
        });
    }
}
