//! Long-running capture. Each channel passes through a VAD gate, and every
//! finished utterance is transcribed and reported on the returned channel.

mod batch;
mod capture;
mod echo;
mod gate;
mod recorder;
mod session;
#[cfg(test)]
mod tests;

pub use batch::start_batch;
pub use recorder::{Handle, Line, Segment};
pub use session::{start, start_with_audio};

use crate::config::RemoteConfig;
use crate::errors;
use std::collections::HashMap;
use crate::{audio, bridge, remote, system};
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FRAME_MS: u32 = 30;
pub(crate) const MIC_SIGNAL_THRESHOLD: f32 = 0.004;
const HANG_FRAMES: usize = 16;
const PRE_FRAMES: usize = 6;
const MAX_SECS: usize = 30;
