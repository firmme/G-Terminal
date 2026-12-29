//! The transfer queue: what a pane sends or receives, how a batch is planned,
//! and how conflicts and progress are polled while it runs.

use super::*;
use g_terminal::LockExt;

#[derive(Default)]
struct BatchCounts {
    pending: usize,
    done: usize,
    skipped: usize,
    retryable: usize,
}

fn take_ready_plan(
    queue: &mut std::collections::VecDeque<PendingBatch>,
) -> Option<(PendingBatch, PlanResult)> {
    let result = queue.front()?.plan.locked().take()?;
    Some((queue.pop_front()?, result))
}

impl Files {
    pub fn start_terminal_zmodem(
        &mut self,
        stream: g_terminal::session::BridgeStream,
        upload: bool,
        local: PathBuf,
        ctx: &egui::Context,
    ) {
        let name = local
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "ZMODEM".into());
        let Some((handle, operation)) = self.begin(&name) else {
            return;
        };
        let wake = wake(ctx);
        remote::runtime().spawn(async move {
            let result: anyhow::Result<String> = async {
                let mut stream = stream;
                if upload {
                    g_terminal::ztransfer::send(&mut stream, &local, &handle).await?;
                    Ok("ZMODEM 上传完成".into())
                } else {
                    let saved =
                        g_terminal::ztransfer::receive(&mut stream, &local, &handle).await?;
                    Ok(format!("ZMODEM 已保存到 {}", saved.display()))
                }
            }
            .await;
            *operation.locked() = Some(result.map_err(|e| format!("{e:#}")));
            wake();
        });
    }
    pub(super) fn next_batch_id(&mut self) -> u64 {
        self.batch_seq += 1;
        self.batch_seq
    }
    pub(super) fn queue(
        &mut self,
        local: PathBuf,
        remote: String,
        direction: Direction,
        ctx: &egui::Context,
    ) {
        if self.is_queued(&local, &remote) {
            self.notice = Some("文件已在队列中".into());
            return;
        }
        // Single-file rows use the actual source size reported by the worker.
        let planned = 0;
        let id = self.next_batch_id();
        self.batches.push(BatchMeta {
            id,
            name: file_name_of(&local),
            directory: false,
            direction,
        });
        ctx.request_repaint();
        self.push_transfer(remote::TransferSpec {
            local,
            remote,
            direction,
            planned,
            batch: id,
            batch_size: 1,
            policy: Arc::new(Mutex::new(remote::BatchPolicy::default())),
        });
    }
    pub(super) fn is_queued(&self, local: &Path, remote: &str) -> bool {
        self.transfers
            .iter()
            .any(|t| t.local == local && t.remote == remote && !t.state.locked().status.finished())
    }
    fn push_transfer(&mut self, spec: remote::TransferSpec) {
        self.transfers.push(Arc::new(Transfer::new(
            self.connection.clone(),
            spec,
            self.conflicts.clone(),
        )));
    }
    /// Queues a file, or walks a directory and queues everything under it.
    pub(super) fn transfer(
        &mut self,
        local: PathBuf,
        remote: String,
        direction: Direction,
        directory: bool,
        ctx: &egui::Context,
    ) {
        let ready = match direction {
            Direction::Upload => self.remote_ready(),
            Direction::Download => self.local_ready(),
        };
        if !ready {
            self.error = Some("请等待目标目录加载成功后再传输".into());
            return;
        }
        if directory {
            self.start_batch(file_name_of(&local), local, remote, direction, ctx);
        } else {
            self.queue(local, remote, direction, ctx);
        }
    }
    /// Starts a directory transfer. The walk runs off the UI thread; the entries it
    /// finds are queued once it lands, which is why this returns immediately.
    pub(super) fn start_batch(
        &mut self,
        name: String,
        local_root: PathBuf,
        remote_root: String,
        direction: Direction,
        ctx: &egui::Context,
    ) {
        let id = self.next_batch_id();
        let plan: PlanSlot = Arc::new(Mutex::new(None));
        let slot = plan.clone();
        let connection = self.connection.clone();
        let wake = wake(ctx);
        remote::runtime().spawn(async move {
            let result = async {
                let sftp = connection.sftp("遍历目录").await?;
                match direction {
                    Direction::Upload => {
                        remote::plan_upload(&sftp, &local_root, &remote_root).await
                    }
                    Direction::Download => {
                        remote::plan_download(&sftp, &remote_root, &local_root).await
                    }
                }
            }
            .await;
            *slot.locked() = Some(result.map_err(|e| format!("{e:#}")));
            wake();
        });
        self.pending_batches.push_back(PendingBatch {
            id,
            name,
            direction,
            plan,
        });
    }
    /// Turns a finished directory walk into queue entries.
    pub(super) fn poll_batch(&mut self, ctx: &egui::Context) {
        let Some((pending, planned)) = take_ready_plan(&mut self.pending_batches) else {
            return;
        };
        if !self.pending_batches.is_empty() {
            ctx.request_repaint();
        }
        let files = match planned {
            Ok(files) => files,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        if files.is_empty() {
            self.notice = Some(format!("{} 目录已创建（无文件）", pending.name));
            return;
        }
        let mut queued: std::collections::HashSet<_> = self
            .transfers
            .iter()
            .filter(|t| !t.state.locked().status.finished())
            .map(|t| (t.local.clone(), t.remote.clone()))
            .collect();
        let files: Vec<_> = files
            .into_iter()
            .filter(|file| queued.insert((file.local.clone(), file.remote.clone())))
            .collect();
        let size = files.len();
        if size == 0 {
            self.notice = Some("文件已在队列中".into());
            return;
        }
        self.batches.push(BatchMeta {
            id: pending.id,
            name: pending.name,
            directory: true,
            direction: pending.direction,
        });
        // One policy for the whole batch, so an "apply to all" answer covers it and
        // stops at its edge.
        let policy = Arc::new(Mutex::new(remote::BatchPolicy::default()));
        for file in files {
            self.push_transfer(remote::TransferSpec {
                local: file.local,
                remote: file.remote,
                direction: pending.direction,
                planned: file.size,
                batch: pending.id,
                batch_size: size,
                policy: policy.clone(),
            });
        }
    }
    /// Picks up a conflict a queued transfer is blocked on.
    pub(super) fn poll_conflict(&mut self) {
        while let Ok(conflict) = self.conflict_rx.try_recv() {
            // One at a time is all the transfer gate allows, so the newest is the
            // only live one.
            self.conflict = Some(conflict);
        }
    }
    /// The conflict dialog. Answers the transfer waiting on it, then forgets it.
    pub(super) fn show_conflict(&mut self, ctx: &egui::Context, p: Palette) {
        let focus = editing::window_focus(ctx, "sftp-transfer-conflict", self.conflict.is_some());
        let Some(conflict) = &self.conflict else {
            return;
        };
        let (name, existing, incoming, batch_size, batch) = (
            conflict.name.clone(),
            conflict.existing,
            conflict.incoming,
            conflict.batch_size,
            conflict.batch,
        );
        let mut answer = None;
        // A modal, not a window: the transfer is blocked until this is answered,
        // and a window that shares the file window's grey made it easy to miss.
        // The backdrop dims everything behind it, so there is no doubt about
        // what is being asked or where the answer goes.
        // A modal with a real header and a warn-coloured edge: the transfer is
        // blocked until this is answered, so it has to read as one dialog rather
        // than as a heap of equally sized lines and buttons.
        egui::Modal::new(egui::Id::new("sftp-transfer-conflict"))
            .frame(crate::dialog::frame(p))
            .show(ctx, |ui| {
                crate::dialog::form_style(ui, p);
                ui.set_width(480.0);
                let cancel =
                    crate::dialog::header(ui, "文件传输冲突", crate::icons::Icon::Warning, p, true);
                egui::Frame::new().inner_margin(12).show(ui, |ui| {
                    answer = conflict_body(ui, &name, existing, incoming, batch_size, p, focus);
                });
                if cancel {
                    answer = Some(remote::ConflictChoice::CancelRemaining);
                }
            });
        let Some(choice) = answer else {
            return;
        };
        if let Some(mut conflict) = self.conflict.take()
            && let Some(sender) = conflict.answer.take()
        {
            let _ = sender.send(choice);
        }
        // 取消剩余 has to stop entries that have not reached the front of the queue
        // yet, not just the one that asked: the policy only applies at the next
        // checkpoint, which a queued entry has not reached.
        if choice == remote::ConflictChoice::CancelRemaining {
            for transfer in &self.transfers {
                if transfer.batch == batch {
                    transfer.cancel();
                }
            }
        }
    }
    /// Refreshes the destination pane once a transfer settles, so a drop shows up
    /// without pressing 刷新.
    pub(super) fn poll_transfers(&mut self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering;
        let mut changed = std::collections::HashSet::new();
        for transfer in &self.transfers {
            if transfer.settled.swap(false, Ordering::AcqRel) {
                changed.insert(transfer.batch);
            }
        }
        // One consumer drains this snapshot even if the window stops repainting.
        if self
            .transfer_worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
        {
            let queued: Vec<_> = self
                .transfers
                .iter()
                .filter(|t| t.state.locked().status == TransferStatus::Queued)
                .cloned()
                .collect();
            if !queued.is_empty() {
                let wake = self.wake.clone();
                self.transfer_worker = Some(remote::runtime().spawn(async move {
                    for transfer in queued {
                        transfer.run(&wake).await;
                    }
                    wake();
                }));
            }
        }
        if !changed.is_empty() {
            let mut totals = std::collections::HashMap::<u64, BatchCounts>::new();
            let mut refresh_local = false;
            let mut refresh_remote = false;
            for t in &self.transfers {
                if !changed.contains(&t.batch) {
                    continue;
                }
                let counts = totals.entry(t.batch).or_default();
                match t.state.locked().status {
                    TransferStatus::Queued | TransferStatus::Running => counts.pending += 1,
                    TransferStatus::Completed => counts.done += 1,
                    TransferStatus::Cancelled | TransferStatus::Skipped => counts.skipped += 1,
                    TransferStatus::Failed | TransferStatus::Paused => counts.retryable += 1,
                }
            }
            for batch in &self.batches {
                let Some(&BatchCounts {
                    pending: 0,
                    done,
                    skipped,
                    retryable,
                }) = totals.get(&batch.id)
                else {
                    continue;
                };
                if retryable == 0 {
                    self.notice = Some(format!(
                        "{} · 完成 {done}，跳过或取消 {skipped}",
                        batch.name
                    ));
                }
                if done > 0 {
                    match batch.direction {
                        Direction::Download => refresh_local = true,
                        Direction::Upload => refresh_remote = true,
                    }
                }
            }
            if refresh_local {
                self.refresh_local();
            }
            if refresh_remote {
                self.reload_remote(ctx);
            }
        }
        if !self.transfers.is_empty() {
            let now = std::time::Instant::now();
            if now >= self.prune_at {
                self.prune_queue();
                self.prune_at = now + std::time::Duration::from_secs(1);
            }
            ctx.request_repaint_after(self.prune_at.saturating_duration_since(now));
        }
    }
    /// Drops settled queue entries once they are old news.
    ///
    /// Nothing removed them before, and each one holds an `Arc<Connection>` and a
    /// handful of `Arc`s beyond that — a directory transfer would pin thousands of
    /// them, and the connection with them, for the life of the window.
    pub(super) fn prune_queue(&mut self) {
        /// A backstop for pathological queues, regardless of age.
        const KEEP_SETTLED: usize = 40;
        /// How long a finished row stays on screen. Long enough to read the
        /// outcome, short enough that a cancelled transfer does not sit there for
        /// the rest of the session.
        const LINGER: std::time::Duration = std::time::Duration::from_secs(6);
        let now = std::time::Instant::now();
        // A batch with entries still running keeps all of them: the group's
        // progress bar sums its members, so dropping a finished one would make the
        // bar run backwards.
        let unfinished: std::collections::HashSet<u64> = self
            .transfers
            .iter()
            .filter(|transfer| !transfer.state.locked().status.finished())
            .map(|transfer| transfer.batch)
            .collect();
        let finished: Vec<_> = self
            .batches
            .iter()
            .filter(|batch| !unfinished.contains(&batch.id))
            .map(|batch| batch.id)
            .collect();
        let mut doomed: std::collections::HashSet<_> = settled_to_drop(&finished, KEEP_SETTLED)
            .iter()
            .copied()
            .collect();
        let mut last = std::collections::HashMap::<u64, std::time::Instant>::new();
        for t in &self.transfers {
            if !unfinished.contains(&t.batch)
                && let Some(at) = *t.settled_at.locked()
            {
                last.entry(t.batch)
                    .and_modify(|v| *v = (*v).max(at))
                    .or_insert(at);
            }
        }
        doomed.extend(
            last.into_iter()
                .filter(|(_, at)| now.saturating_duration_since(*at) >= LINGER)
                .map(|(id, _)| id),
        );
        if doomed.is_empty() {
            return;
        }
        self.transfers.retain(|t| !doomed.contains(&t.batch));
        // A batch with no members left would render as nothing, but its id would
        // keep the sequence growing.
        let live: std::collections::HashSet<u64> = self
            .transfers
            .iter()
            .map(|transfer| transfer.batch)
            .collect();
        self.batches.retain(|batch| live.contains(&batch.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_directory_drops_keep_both_plans_in_drop_order() {
        let batch = |id, result| PendingBatch {
            id,
            name: format!("dir{id}"),
            direction: Direction::Upload,
            plan: Arc::new(Mutex::new(result)),
        };
        let mut queue =
            std::collections::VecDeque::from([batch(1, None), batch(2, Some(Ok(Vec::new())))]);
        assert!(take_ready_plan(&mut queue).is_none());
        *queue[0].plan.locked() = Some(Err("denied".into()));
        let (first, result) = take_ready_plan(&mut queue).unwrap();
        assert_eq!(first.id, 1);
        assert!(result.is_err());
        let (second, result) = take_ready_plan(&mut queue).unwrap();
        assert_eq!(second.id, 2);
        assert!(result.is_ok());
        assert!(queue.is_empty());
    }
}
