use crate::app::prelude::*;
use tenca::tr;
use crate::app::*;

impl Tenca {
    pub(crate) fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.config.onboarded = true;
        self.config.save();
        self.route = Route::Meetings;
        self.live = false;
        self.notice = None;
        self.checking = false;
        cx.notify();
    }

    pub(crate) fn check_permissions(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        let message = if platform::MACOS {
            "Checking permissions. macOS may ask for your microphone and system audio."
        } else {
            "Checking the microphone and the audio monitor…"
        };
        self.notice = Some(Notice::info_key(message));
        cx.notify();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let report = cx
                    .background_executor()
                    .spawn(async move { preflight::permissions() })
                    .await;
                this.update(&mut cx, |this, cx| {
                    this.checking = false;
                    if report.ok() {
                        this.finish_onboarding(cx);
                    } else {
                        this.notice = Some(Notice::error(report.summary(), report.fix()));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }
}
