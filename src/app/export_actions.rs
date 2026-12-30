use crate::app::prelude::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn copy_export(&mut self, kind: ExportKind, cx: &mut Context<Self>) {
        let Some(path) = self.current_meeting_path().map(Path::to_path_buf) else {
            return;
        };
        let Some(meeting) = self.viewing.as_ref().map(|open| &open.meeting) else {
            return;
        };
        if platform::copy(&kind.text(meeting)) {
            self.notice = Some(Notice::success_args(
                "Copied {kind}.",
                &[("kind", NoticeArg::key(kind.label_key()))],
            ));
            let target = match kind {
                ExportKind::Transcript => Copied::Transcript,
                ExportKind::Summary => Copied::Summary,
            };
            self.flash_copied(target, path, cx);
        } else {
            self.notice = Some(Notice::error_args(
                "Couldn't copy the {kind} to the clipboard.",
                &[("kind", NoticeArg::key(kind.label_key()))],
                None,
            ));
            cx.notify();
        }
    }

    pub(crate) fn copy_markdown(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Ok(text) = std::fs::read_to_string(path) else {
            self.notice = Some(Notice::error_key(
                "Couldn't read the meeting file to copy it.",
                None,
            ));
            cx.notify();
            return;
        };
        if platform::copy(&text) {
            self.flash_copied(Copied::Markdown, path.to_path_buf(), cx);
        } else {
            self.notice = Some(Notice::error_key("Couldn't copy to the clipboard.", None));
            cx.notify();
        }
    }

    fn flash_copied(&mut self, target: Copied, path: PathBuf, cx: &mut Context<Self>) {
        self.copied = Some(CopiedFlash { target, path });
        self.copied_seq = self.copied_seq.wrapping_add(1);
        let seq = self.copied_seq;
        cx.notify();
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor()
                    .timer(Duration::from_millis(1400))
                    .await;
                let _ = this.update(&mut cx, |this, cx| {
                    if this.copied_seq == seq {
                        this.copied = None;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn save_export(
        &mut self,
        meeting_path: &Path,
        kind: ExportKind,
        cx: &mut Context<Self>,
    ) {
        let Some(meeting) = self.viewing.as_ref().map(|open| &open.meeting) else {
            return;
        };
        let text = kind.text(meeting);
        let label_key = kind.label_key();
        let directory = match meeting_path.parent() {
            Some(parent) if parent.is_dir() => parent.to_path_buf(),
            _ => platform::documents_dir(),
        };
        let suggested = export::path(meeting_path, kind)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("meeting.{}.{}", kind.suffix(), kind.extension()));
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let result = receiver.await;
                let _ = this.update(&mut cx, |this, cx| {
                    match result {
                        Ok(Ok(Some(target))) => match std::fs::write(&target, text) {
                            Ok(()) => {
                                let name = target
                                    .file_name()
                                    .map(|name| name.to_string_lossy().to_string())
                                    .unwrap_or_else(|| target.display().to_string());
                                this.notice = Some(Notice::success_args(
                                    "Saved {name}.",
                                    &[("name", name.into())],
                                ));
                            }
                            Err(err) => {
                                this.notice = Some(Notice::error_args(
                                    "Couldn't save the {label} to {path}: {reason}.",
                                    &[
                                        ("label", NoticeArg::key(label_key)),
                                        ("path", target.display().to_string().into()),
                                        ("reason", errors::io_problem(&err).into()),
                                    ],
                                    None,
                                ));
                            }
                        },
                        Ok(Ok(None)) => {}
                        Ok(Err(err)) => {
                            eprintln!("save dialog: {err:#}");
                            this.notice = Some(Notice::error_key("Couldn't open the save dialog. Check that a system file picker is available, then try again.", None));
                        }
                        Err(_) => {
                            this.notice = Some(Notice::error_key("The save dialog closed before a file was chosen.", None));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
