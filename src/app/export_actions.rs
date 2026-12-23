use crate::app::prelude::*;
use crate::app::*;

impl Tenca {
    pub(crate) fn copy_export(&mut self, kind: ExportKind, cx: &mut Context<Self>) {
        let Some(meeting) = self.viewing.as_ref().map(|open| &open.meeting) else {
            return;
        };
        platform::copy(&kind.text(meeting));
        self.notice = Some(Notice::info(format!("Copied {}.", kind.label())));
        cx.notify();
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
        let label = kind.label();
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
                                this.notice = Some(Notice::info(format!("Saved {name}.")));
                            }
                            Err(err) => {
                                this.notice = Some(Notice::error(
                                    format!(
                                        "Couldn't save the {label} to {}: {}.",
                                        target.display(),
                                        errors::io_problem(&err)
                                    ),
                                    None,
                                ));
                            }
                        },
                        Ok(Ok(None)) => {}
                        Ok(Err(err)) => {
                            eprintln!("save dialog: {err:#}");
                            this.notice = Some(Notice::error(
                                "Couldn't open the save dialog. Check that a system file picker is available, then try again.",
                                None,
                            ));
                        }
                        Err(_) => {
                            this.notice = Some(Notice::error(
                                "The save dialog closed before a file was chosen.",
                                None,
                            ));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
