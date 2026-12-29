//! Queue presentation, including recoverable failures in directory transfers.
use super::*;

impl Files {
    pub(super) fn show_queue(&self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("传输队列").strong());
            let pending = self
                .transfers
                .iter()
                .filter(|t| t.state.locked().status.pending())
                .count();
            if self.transfers.is_empty() && self.pending_batches.is_empty() {
                ui.label(hint("暂无任务", p));
            } else {
                ui.label(hint(
                    &format!("待处理 {pending} · 共 {} 个文件", self.transfers.len()),
                    p,
                ));
            }
            if !self.pending_batches.is_empty() {
                ui.label(hint(
                    &format!("正在扫描 {} 个目录", self.pending_batches.len()),
                    p,
                ));
            }
        });
        if !self.transfers.is_empty() {
            let mut groups = std::collections::HashMap::<u64, Vec<&Transfer>>::new();
            for transfer in &self.transfers {
                groups.entry(transfer.batch).or_default().push(transfer);
            }
            egui::ScrollArea::vertical()
                .id_salt("transfers")
                .max_height(150.0)
                .show(ui, |ui| {
                    for batch in &self.batches {
                        let Some(members) = groups.get(&batch.id) else {
                            continue;
                        };
                        let Some(first) = members.first() else {
                            continue;
                        };
                        if !batch.directory {
                            transfer_row(ui, first, p, ctx, false);
                            continue;
                        }
                        let planned: u64 = members.iter().map(|t| t.planned).sum();
                        let settled: u64 = members
                            .iter()
                            .map(|t| {
                                let s = t.state.locked();
                                // Count skipped files as settled too.
                                if s.status.finished() {
                                    t.planned
                                } else {
                                    s.done
                                }
                            })
                            .sum();
                        let finished = members
                            .iter()
                            .filter(|t| t.state.locked().status.finished())
                            .count();
                        ui.horizontal(|ui| {
                            direction_mark(ui, batch.direction, p);
                            ui.label(RichText::new(format!("{}/", batch.name)));
                            ui.add(
                                egui::ProgressBar::new(if planned == 0 {
                                    0.0
                                } else {
                                    settled as f32 / planned as f32
                                })
                                .desired_width(160.0)
                                .show_percentage(),
                            );
                            ui.label(hint(
                                &format!(
                                    "{} / {} · {}/{} 个文件",
                                    format_size(settled),
                                    format_size(planned),
                                    finished,
                                    members.len()
                                ),
                                p,
                            ));
                        });
                        let retryable: Vec<_> = members
                            .iter()
                            .filter(|t| t.state.locked().status.retryable())
                            .collect();
                        if !retryable.is_empty()
                            && ui
                                .button(format!("继续或重试全部 ({})", retryable.len()))
                                .clicked()
                        {
                            for t in retryable {
                                t.retry();
                            }
                            ctx.request_repaint();
                        }
                        for (i, transfer) in members.iter().enumerate() {
                            let status = transfer.state.locked().status;
                            if status == TransferStatus::Running || status.retryable() {
                                ui.indent((batch.id, i), |ui| {
                                    transfer_row(ui, transfer, p, ctx, true)
                                });
                            }
                        }
                    }
                });
        }
    }
}
