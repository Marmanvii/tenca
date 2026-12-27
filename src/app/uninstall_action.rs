use crate::app::prelude::*;
use tenca::tr;
use crate::app::*;

impl Tenca {
    pub(crate) fn uninstall_now(&mut self, cx: &mut Context<Self>) {
        let mut paths = vec![uninstall::support_dir()];
        paths.extend(uninstall::app_files());
        if let Some(bundle) = uninstall::bundle_path() {
            paths.push(bundle);
        }
        if self.delete_meetings {
            paths.push(uninstall::documents_dir());
        }
        match uninstall::spawn_removal(&paths) {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.confirm_uninstall = false;
                self.notice = Some(Notice::error(
                    tr!(
                        "Couldn't start the uninstall: {reason}.",
                        reason = errors::io_problem(&err)
                    ),
                    None,
                ));
                cx.notify();
            }
        }
    }
}
