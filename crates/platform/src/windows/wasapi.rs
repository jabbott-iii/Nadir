// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Audio output on Windows: the default output device, through WASAPI (the
//! Windows Audio Session API) in shared mode, in which the system mixes the
//! stream with other programs' sound and converts it to the device's format.
//!
//! An audio thread of the stream's own starts COM, joins the [`MMCSS_TASK`]
//! task of the Multimedia Class Scheduler Service (MMCSS), which raises its
//! priority, and opens the device: it asks for 32-bit float samples at the
//! rate and channels of the config, which the system converts
//! (`AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`), and for an event that the system
//! signals each time the device has taken frames from the stream's buffer
//! (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`). The thread fills the whole buffer,
//! starts the stream, then at each signal, or after [`WAIT_MS`] at the
//! latest, so that it sees a stop, renders as many frames as the buffer has
//! room for (its size less its padding, the frames not played yet) and hands
//! them over. Finding the buffer empty when it hands frames over, because
//! the wake or the render came late, is an underrun: WASAPI reports none
//! itself.
//!
//! A call that fails, as every call does with `AUDCLNT_E_DEVICE_INVALIDATED`
//! once the device is unplugged or disabled, or a device that takes no frames
//! for [`STALL`], loses the device: the thread releases it, logs why, and goes
//! on rendering in time while it tries to open the default device again every
//! [`RETRY`]. A device that does not open at the start is treated the same
//! way.

use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::{self, NonNull};
use core::{fmt, mem};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nadir_core::log::{info, warn};
use nadir_sys::windows::avrt::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW};
use nadir_sys::windows::kernel32::{
    CloseHandle, CreateEventW, WAIT_OBJECT_0, WAIT_TIMEOUT, WaitForSingleObject,
};
use nadir_sys::windows::ole32::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use nadir_sys::windows::types::HRESULT;
use nadir_sys::windows::wasapi::{
    AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_ENDPOINT_CREATE_FAILED,
    AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, CLSID_MMDeviceEnumerator, IAudioClient,
    IAudioClientVtbl, IAudioRenderClient, IAudioRenderClientVtbl, IID_IAudioClient,
    IID_IAudioRenderClient, IID_IMMDeviceEnumerator, IMMDevice, IMMDeviceEnumerator,
    IMMDeviceEnumeratorVtbl, IMMDeviceVtbl, IUnknown, IUnknownVtbl, KSAUDIO_SPEAKER_3POINT0,
    KSAUDIO_SPEAKER_5POINT0, KSAUDIO_SPEAKER_5POINT1_SURROUND, KSAUDIO_SPEAKER_7POINT0,
    KSAUDIO_SPEAKER_7POINT1_SURROUND, KSAUDIO_SPEAKER_MONO, KSAUDIO_SPEAKER_QUAD,
    KSAUDIO_SPEAKER_STEREO, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_EXTENSIBLE, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eConsole, eRender,
};

use crate::PlatformError;
use crate::audio::{AudioOutputConfig, AudioRender};

/// The MMCSS task that the audio thread joins: the one Windows sets up for
/// games.
const MMCSS_TASK: &str = "Games";

/// How long a lost device waits between tries to open it again.
const RETRY: Duration = Duration::from_secs(1);

/// The longest one wait for the device's signal lasts, so that a stop is
/// seen.
const WAIT_MS: u32 = 20;

/// How long a device may take no frames before it is lost.
const STALL: Duration = Duration::from_secs(2);

/// How long opening a stream waits for its device to open.
const OPEN_WAIT: Duration = Duration::from_secs(2);

/// How long dropping a stream waits for its thread.
const JOIN_WAIT: Duration = Duration::from_secs(2);

/// What `IAudioClient::Initialize` asks of the stream: an event for each
/// time the device takes frames, and the system's conversion of the format
/// to the device's, with its better resampler.
const STREAM_FLAGS: u32 = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

/// The errors after which a device is treated as not there, rather than as
/// refusing the format: tried again every [`RETRY`], quietly.
const ABSENT: [HRESULT; 4] = [
    AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_ENDPOINT_CREATE_FAILED,
    AUDCLNT_E_SERVICE_NOT_RUNNING,
];

/// The bytes of a [`WAVEFORMATEXTENSIBLE`] after its [`WAVEFORMATEX`], as
/// the latter's `cbSize` gives them.
const EXTENSION: u16 = 22;

const _: () =
    assert!(size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>() == EXTENSION as usize);

/// How long the stream waits, and for what. The tests shorten them.
#[derive(Clone, Copy, Debug)]
struct Timing {
    retry: Duration,
    wait_ms: u32,
    stall: Duration,
    open_wait: Duration,
    join_wait: Duration,
}

const TIMING: Timing = Timing {
    retry: RETRY,
    wait_ms: WAIT_MS,
    stall: STALL,
    open_wait: OPEN_WAIT,
    join_wait: JOIN_WAIT,
};

/// The time, as the loop reads it and waits for it, so that the tests can
/// run it on a clock of their own.
trait Clock {
    fn now(&self) -> Instant;
    fn sleep_until(&self, deadline: Instant);
}

/// The system's clock.
struct Wall;

impl Clock for Wall {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep_until(&self, deadline: Instant) {
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
    }
}

/// What the device took, or what a stream with no device renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Format {
    sample_rate: u32,
    channels: u16,
    buffer_frames: usize,
}

impl Format {
    /// What `IAudioClient::Initialize` asks of a device for `config`: a
    /// buffer of its latency, which the system can make longer.
    fn nominal(config: &AudioOutputConfig) -> Self {
        let buffer = u64::from(config.sample_rate) * u64::from(config.latency_ms) / 1000;
        Self {
            sample_rate: config.sample_rate,
            channels: config.channels,
            buffer_frames: usize::try_from(buffer).unwrap_or(usize::MAX),
        }
    }

    /// The samples of the whole buffer.
    fn samples(self) -> usize {
        self.buffer_frames
            .saturating_mul(usize::from(self.channels))
    }

    /// The frames rendered at a time while there is no device: a quarter of
    /// the buffer, as on Linux.
    fn period_frames(self) -> usize {
        (self.buffer_frames / 4).max(1)
    }

    /// How long `frames` frames play: at most a day, which nothing here
    /// comes near.
    fn time_of(self, frames: usize) -> Duration {
        let seconds = frames as f64 / f64::from(self.sample_rate.max(1));
        Duration::from_secs_f64(seconds.min(86_400.0))
    }
}

/// How the first open went, as the thread tells [`start`].
enum Opening {
    /// Not done yet.
    Waiting,
    /// The device opened, or did not and is tried again: the stream plays.
    Started,
    /// The device opened, but refused the format, or COM did not start.
    Refused(PlatformError),
    /// `start` stopped waiting: the thread goes on as if there were no
    /// device, and a refusal is logged rather than returned.
    Abandoned,
}

/// The first open's outcome, behind a lock that `start` waits on.
struct Handshake {
    opening: Mutex<Opening>,
    changed: Condvar,
}

impl Handshake {
    fn lock(&self) -> MutexGuard<'_, Opening> {
        self.opening.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells `start` of `error`, if it still waits, and returns whether it
    /// did.
    fn refuse(&self, error: PlatformError) -> Result<(), PlatformError> {
        let mut opening = self.lock();
        if matches!(*opening, Opening::Waiting) {
            *opening = Opening::Refused(error);
            self.changed.notify_all();
            Ok(())
        } else {
            Err(error)
        }
    }
}

/// The audio thread's end, however it comes: a return or a panic. It is the
/// first local of the thread, so it drops last, after the render.
struct Ending {
    buffer_frames: Arc<AtomicUsize>,
    handshake: Arc<Handshake>,
    /// Disconnects the stream's `finished` when this is dropped.
    _done: mpsc::Sender<()>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        // No device plays from here.
        self.buffer_frames.store(0, Ordering::Relaxed);
        // `start` hears of the end only if it still waits; past that, the
        // panic hook has reported a panic, and a return was logged.
        let _ = self.handshake.refuse(PlatformError::AudioCallFailed {
            call: "the audio thread",
            error: "it ended before it had opened the device".to_string(),
        });
    }
}

/// The audio thread of a stream. Dropping it stops the thread, and the
/// thread releases the device.
pub(crate) struct Stream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Disconnects when the thread ends, however it ends. In a mutex only
    /// so that the stream is `Sync`: the drop alone reads it.
    finished: Mutex<mpsc::Receiver<()>>,
    /// The frames of the device's buffer, or 0 while there is no device.
    buffer_frames: Arc<AtomicUsize>,
    sample_rate: u32,
    join_wait: Duration,
}

impl Stream {
    pub(crate) fn latency(&self) -> Option<Duration> {
        let frames = self.buffer_frames.load(Ordering::Relaxed);
        (frames > 0)
            .then(|| Duration::from_secs_f64(frames as f64 / f64::from(self.sample_rate.max(1))))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Only the flag is shared, so no ordering is needed beyond its own.
        self.stop.store(true, Ordering::Relaxed);
        let Some(thread) = self.thread.take() else {
            return;
        };
        let finished = self
            .finished
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        match finished.recv_timeout(self.join_wait) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                // A thread that panicked, in a render that panicked, has
                // had its panic reported by the hook; passing it on from a
                // drop could abort the process.
                let _ = thread.join();
            }
            // A call of the system's holds it, as one to a device driver
            // that does not answer. Dropping the handle lets it go.
            Err(RecvTimeoutError::Timeout) => warn!(
                "the audio thread did not stop within {} s: it is left to end with the process",
                self.join_wait.as_secs_f64()
            ),
        }
    }
}

/// Opens the audio output on a new audio thread: see
/// [`open_audio`](crate::open_audio). The config is valid.
pub(crate) fn open(
    config: &AudioOutputConfig,
    render: Box<dyn AudioRender>,
) -> Result<Stream, PlatformError> {
    start(*config, render, TIMING)
}

/// Opens the default device on a new audio thread.
fn start(
    config: AudioOutputConfig,
    render: Box<dyn AudioRender>,
    timing: Timing,
) -> Result<Stream, PlatformError> {
    let stop = Arc::new(AtomicBool::new(false));
    let buffer_frames = Arc::new(AtomicUsize::new(0));
    let handshake = Arc::new(Handshake {
        opening: Mutex::new(Opening::Waiting),
        changed: Condvar::new(),
    });
    let (done, finished) = mpsc::channel::<()>();
    let ending = Ending {
        buffer_frames: Arc::clone(&buffer_frames),
        handshake: Arc::clone(&handshake),
        _done: done,
    };
    let thread = {
        let stop = Arc::clone(&stop);
        let buffer_frames = Arc::clone(&buffer_frames);
        let handshake = Arc::clone(&handshake);
        thread::Builder::new()
            .name("nadir-audio".to_string())
            .spawn(move || {
                let _ending = ending;
                // Declared after `_ending`, so dropped before it, on a
                // return or a panic: the stream's drop waits for the
                // render's drop too.
                let mut render = render;
                run(
                    &config,
                    render.as_mut(),
                    &stop,
                    &buffer_frames,
                    &handshake,
                    timing,
                );
            })
            .map_err(|error| PlatformError::AudioCallFailed {
                call: "std::thread::Builder::spawn",
                error: error.to_string(),
            })?
    };
    // From here, dropping the stream stops and joins the thread.
    let stream = Stream {
        stop,
        thread: Some(thread),
        finished: Mutex::new(finished),
        buffer_frames,
        sample_rate: config.sample_rate,
        join_wait: timing.join_wait,
    };
    let opening = handshake.lock();
    let (mut opening, _) = handshake
        .changed
        .wait_timeout_while(opening, timing.open_wait, |opening| {
            matches!(opening, Opening::Waiting)
        })
        .unwrap_or_else(PoisonError::into_inner);
    match mem::replace(&mut *opening, Opening::Abandoned) {
        Opening::Refused(error) => Err(error),
        Opening::Waiting => {
            warn!(
                "the audio device is slow to open: going on without it for now, after {} s",
                timing.open_wait.as_secs_f64()
            );
            Ok(stream)
        }
        Opening::Started | Opening::Abandoned => Ok(stream),
    }
}

/// The audio thread: COM and MMCSS, the first open, whose outcome goes to
/// `start`, then [`play`].
fn run(
    config: &AudioOutputConfig,
    render: &mut dyn AudioRender,
    stop: &AtomicBool,
    buffer_frames: &AtomicUsize,
    handshake: &Handshake,
    timing: Timing,
) {
    // The first local, so dropped last: COM ends after every object of the
    // thread's is released, on a return or a panic.
    let _com = match Com::start() {
        Ok(com) => com,
        Err(fault) => {
            if let Err(error) = handshake.refuse(fault.into_error()) {
                warn!("the audio thread ended: {error}");
            }
            return;
        }
    };
    // Without it, the thread plays at its normal priority, as on Linux.
    let _boost = Boost::start();
    let retry = timing.retry.as_secs_f64();
    let (device, refused) = match Endpoint::open(config) {
        Ok(open) => {
            // Before `start` returns, so that the stream it gives has its
            // latency.
            buffer_frames.store(open.1.buffer_frames, Ordering::Relaxed);
            (Some(open), None)
        }
        // No device, or one that is gone or held: as a device lost.
        Err(failure) if failure.kind == Kind::Absent => {
            warn!(
                "no audio device: {}. Trying to open it again every {retry} s",
                failure.fault
            );
            (None, None)
        }
        Err(failure) => (None, Some(failure.fault)),
    };
    match refused {
        Some(fault) => {
            if let Err(error) = handshake.refuse(fault.into_error()) {
                warn!(
                    "the audio device opened, but did not take the format: {error}. Trying \
                     again every {retry} s"
                );
            } else {
                return;
            }
        }
        None => {
            let mut opening = handshake.lock();
            if matches!(*opening, Opening::Waiting) {
                *opening = Opening::Started;
                handshake.changed.notify_all();
            }
        }
    }
    let mut refusal = refused;
    let reopen = || match Endpoint::open(config) {
        Ok(open) => {
            refusal = None;
            Some(open)
        }
        Err(failure) => {
            if is_new_refusal(&mut refusal, failure) {
                warn!(
                    "the audio device opened, but did not take the format: {}. Trying again \
                     every {retry} s",
                    failure.fault
                );
            }
            None
        }
    };
    play(
        device,
        Format::nominal(config),
        reopen,
        render,
        &Shared {
            stop,
            buffer_frames,
        },
        timing,
        &Wall,
    );
}

/// Whether a try's `failure` is a device that opened and refused the
/// format, other than the try before: such a refusal is logged once, until
/// it changes, or the device goes, or opens.
fn is_new_refusal(last: &mut Option<Fault>, failure: OpenFailure) -> bool {
    let refused = (failure.kind == Kind::Refused).then_some(failure.fault);
    let new = refused.is_some() && refused != *last;
    *last = refused;
    new
}

/// What the loop shares with the stream.
struct Shared<'a> {
    stop: &'a AtomicBool,
    buffer_frames: &'a AtomicUsize,
}

/// A device that the audio thread writes to, as [`play`] sees it, so that
/// the tests can stand one in.
trait Device {
    /// The frames the buffer has room for: its size, less the frames that
    /// the device has not played yet.
    fn room(&mut self) -> Result<usize, Fault>;

    /// Hands the device `samples`: interleaved frames of its channels, no
    /// more than its room. Returns whether its buffer was empty just before:
    /// whether it ran out of frames to play since the write before, if it
    /// had started.
    fn write(&mut self, samples: &[f32]) -> Result<bool, Fault>;

    /// Starts the device playing, once, after the first write.
    fn start(&mut self) -> Result<(), Fault>;

    /// Waits up to `ms` milliseconds for the device to take frames. Running
    /// out of time is no failure.
    fn wait(&mut self, ms: u32) -> Result<(), Fault>;
}

/// Why a device was given up on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    /// A call failed.
    Failed(Fault),
    /// The device took no frames for the stall's time.
    Stalled,
}

/// The audio thread's loop: fill the buffer, start, and keep it filled,
/// until the stop. A device that is lost, or `None` at the start, is waited
/// for with [`wait_for_device`], which keeps time until `reopen` gives one.
fn play<D: Device>(
    mut device: Option<(D, Format)>,
    nominal: Format,
    mut reopen: impl FnMut() -> Option<(D, Format)>,
    render: &mut dyn AudioRender,
    shared: &Shared<'_>,
    timing: Timing,
    clock: &dyn Clock,
) {
    let mut format = device.as_ref().map_or(nominal, |&(_, format)| format);
    let mut buffer = vec![0.0; format.samples()];
    loop {
        if let Some((mut open, _)) = device.take() {
            shared
                .buffer_frames
                .store(format.buffer_frames, Ordering::Relaxed);
            let Some(lost) = feed(
                &mut open,
                format,
                &mut buffer,
                render,
                shared.stop,
                timing,
                clock,
            ) else {
                return;
            };
            shared.buffer_frames.store(0, Ordering::Relaxed);
            drop(open);
            let retry = timing.retry.as_secs_f64();
            match lost {
                Lost::Failed(fault) => warn!(
                    "the audio device stopped: {fault}. Trying to open it again every {retry} s"
                ),
                Lost::Stalled => warn!(
                    "the audio device stopped: it took no frames for {} s. Trying to open it \
                     again every {retry} s",
                    timing.stall.as_secs_f64(),
                ),
            }
        }
        let since = clock.now();
        let Some((found, found_format)) = wait_for_device(
            &mut buffer,
            format,
            &mut reopen,
            render,
            shared.stop,
            timing,
            clock,
        ) else {
            return;
        };
        info!(
            "the audio device is open, after {:.1} s without one",
            clock.now().duration_since(since).as_secs_f64()
        );
        format = found_format;
        // The buffer can change when the device opens again.
        buffer.resize(format.samples(), 0.0);
        device = Some((found, found_format));
    }
}

/// Keeps `device` fed: renders its room, hands it over, starts the device
/// after the first time, and waits for it to take frames, until the stop,
/// when it returns `None`, or until the device is lost.
fn feed<D: Device>(
    device: &mut D,
    format: Format,
    buffer: &mut [f32],
    render: &mut dyn AudioRender,
    stop: &AtomicBool,
    timing: Timing,
    clock: &dyn Clock,
) -> Option<Lost> {
    let channels = usize::from(format.channels);
    let mut started = false;
    let mut progress = clock.now();
    loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        // A device that claims more room than its buffer is held to it.
        let room = match device.room() {
            Ok(room) => room.min(format.buffer_frames),
            Err(fault) => return Some(Lost::Failed(fault)),
        };
        if room > 0 {
            let samples = &mut buffer[..room * channels];
            render.render(samples, format.channels, format.sample_rate);
            match device.write(samples) {
                // Nothing was left to play when this came, because the wake
                // or the render was late: an underrun, after the first fill.
                // It is told before the next render, as on Linux.
                Ok(ran_dry) => {
                    if ran_dry && started {
                        render.underrun();
                    }
                }
                Err(fault) => return Some(Lost::Failed(fault)),
            }
            progress = clock.now();
            if !started {
                if let Err(fault) = device.start() {
                    return Some(Lost::Failed(fault));
                }
                started = true;
            }
        } else if clock.now().duration_since(progress) >= timing.stall {
            return Some(Lost::Stalled);
        }
        if let Err(fault) = device.wait(timing.wait_ms) {
            return Some(Lost::Failed(fault));
        }
    }
}

/// While there is no device: renders a quarter of the buffer at a time, in
/// time with it, so that what plays keeps time, and tries `reopen` every
/// retry. Returns the device once it opens, or `None` at the stop.
fn wait_for_device<D>(
    buffer: &mut [f32],
    format: Format,
    reopen: &mut impl FnMut() -> Option<(D, Format)>,
    render: &mut dyn AudioRender,
    stop: &AtomicBool,
    timing: Timing,
    clock: &dyn Clock,
) -> Option<(D, Format)> {
    let frames = format.period_frames();
    let period = format.time_of(frames);
    let samples = &mut buffer[..frames * usize::from(format.channels)];
    let mut deadline = clock.now();
    let mut next_try = deadline + timing.retry;
    while !stop.load(Ordering::Relaxed) {
        render.render(samples, format.channels, format.sample_rate);
        deadline += period;
        let now = clock.now();
        if deadline > now {
            clock.sleep_until(deadline);
        } else {
            // Behind, after a slow try: go on from now, rather than render
            // the missed periods at once.
            deadline = now;
        }
        if clock.now() >= next_try {
            if let Some(found) = reopen() {
                return Some(found);
            }
            next_try = clock.now() + timing.retry;
        }
    }
    None
}

/// A call that failed, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fault {
    call: &'static str,
    failure: Failure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// The `HRESULT` that the call returned.
    Code(HRESULT),
    /// What else was wrong with what it returned.
    Message(&'static str),
}

impl Fault {
    fn code(call: &'static str, error: HRESULT) -> Self {
        Self {
            call,
            failure: Failure::Code(error),
        }
    }

    fn message(call: &'static str, message: &'static str) -> Self {
        Self {
            call,
            failure: Failure::Message(message),
        }
    }

    fn into_error(self) -> PlatformError {
        PlatformError::AudioCallFailed {
            call: self.call,
            error: self.failure.to_string(),
        }
    }
}

/// As [`PlatformError::AudioCallFailed`] shows it: "`call` failed: why".
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed: {}", self.call, self.failure)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(error) => f.write_str(&describe(*error)),
            Self::Message(message) => f.write_str(message),
        }
    }
}

/// `Ok` for a successful `result`, or the call's fault.
fn check(call: &'static str, result: HRESULT) -> Result<(), Fault> {
    if result < 0 {
        Err(Fault::code(call, result))
    } else {
        Ok(())
    }
}

/// What a device that did not open says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// There is none, or it is gone, held, or out of reach: tried again
    /// quietly, as a device lost.
    Absent,
    /// It opened, but would not take the format, or be set up: logged once,
    /// or returned by the first open.
    Refused,
}

impl Kind {
    /// The kind of a failure after the device was found: one of the errors
    /// of a device that is gone or held, or a refusal.
    fn of(fault: Fault) -> Self {
        match fault.failure {
            Failure::Code(error) if ABSENT.contains(&error) => Self::Absent,
            Failure::Code(_) | Failure::Message(_) => Self::Refused,
        }
    }
}

/// Why a device did not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpenFailure {
    fault: Fault,
    kind: Kind,
}

/// What an `HRESULT` means, with the code in hex, as Microsoft's
/// documentation lists it: the name and meaning of the WASAPI errors that
/// this module tells apart, or the system's text for the rest, as std reads
/// it with `FormatMessageW`, where the system has one.
fn describe(error: HRESULT) -> String {
    const KNOWN: [(HRESULT, &str, &str); 5] = [
        (
            AUDCLNT_E_DEVICE_INVALIDATED,
            "AUDCLNT_E_DEVICE_INVALIDATED",
            "the device was unplugged, disabled or reconfigured",
        ),
        (
            AUDCLNT_E_DEVICE_IN_USE,
            "AUDCLNT_E_DEVICE_IN_USE",
            "another program holds the device in exclusive mode",
        ),
        (
            AUDCLNT_E_ENDPOINT_CREATE_FAILED,
            "AUDCLNT_E_ENDPOINT_CREATE_FAILED",
            "the system could not reach the device",
        ),
        (
            AUDCLNT_E_SERVICE_NOT_RUNNING,
            "AUDCLNT_E_SERVICE_NOT_RUNNING",
            "the Windows Audio service is not running",
        ),
        (
            AUDCLNT_E_UNSUPPORTED_FORMAT,
            "AUDCLNT_E_UNSUPPORTED_FORMAT",
            "the device does not take the format, even converted",
        ),
    ];

    let code = error.cast_unsigned();
    if let Some((_, name, meaning)) = KNOWN.iter().find(|(known, ..)| *known == error) {
        return format!("{meaning} ({name}, 0x{code:08X})");
    }
    let text = io::Error::from_raw_os_error(error).to_string();
    // std adds the number in decimal, which the hex replaces, and says
    // "OS Error" where the system has no text.
    match text.strip_suffix(&format!(" (os error {error})")) {
        Some(text) if !text.starts_with("OS Error") => {
            format!("{} (0x{code:08X})", text.trim_end())
        }
        _ => format!("error 0x{code:08X}"),
    }
}

/// `HRESULT_FROM_WIN32` of `winerror.h`: a Win32 error code, as
/// `GetLastError` gives it, as an `HRESULT` of the Win32 facility (7).
fn from_win32(code: i32) -> HRESULT {
    if code <= 0 {
        code
    } else {
        ((code.cast_unsigned() & 0xFFFF) | 0x8007_0000).cast_signed()
    }
}

/// The calling thread's last Win32 error, as an `HRESULT`.
fn last_error() -> HRESULT {
    from_win32(io::Error::last_os_error().raw_os_error().unwrap_or(0))
}

/// COM, started on the audio thread in the multithreaded apartment, and
/// ended when this is dropped.
struct Com {
    /// Keeps COM on the thread that started it: neither `Send` nor `Sync`,
    /// so it is dropped there.
    _thread: PhantomData<*const ()>,
}

impl Com {
    fn start() -> Result<Self, Fault> {
        // SAFETY: the reserved pointer is null.
        let result = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
        // `S_OK`, or `S_FALSE` if COM ran here already: both need a
        // `CoUninitialize`. The audio thread is new, so it never runs in the
        // other model.
        check("CoInitializeEx", result)?;
        Ok(Self {
            _thread: PhantomData,
        })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start`'s `CoInitializeEx` succeeded on this thread, which
        // a `Com` never leaves, this balances it, and every object of the
        // thread's is released by now: a `Com` is the first local of the
        // function that makes them.
        unsafe { CoUninitialize() };
    }
}

/// The audio thread's place in the MMCSS task [`MMCSS_TASK`], left when this
/// is dropped.
struct Boost(NonNull<c_void>);

impl Boost {
    /// Joins the task, or returns `None` if the system will not let the
    /// thread join it, as when the MMCSS service is off.
    fn start() -> Option<Self> {
        let task = super::wide(MMCSS_TASK);
        let mut index = 0;
        // SAFETY: the name ends with a NUL, and `index` is a place for the
        // task's index, which is 0 for a thread's first call.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(task.as_ptr(), &raw mut index) };
        NonNull::new(handle).map(Self)
    }
}

impl Drop for Boost {
    fn drop(&mut self) {
        // SAFETY: the handle came from `AvSetMmThreadCharacteristicsW` on
        // this thread, which a `Boost`, holding a raw pointer, never leaves,
        // and nothing uses it after.
        let left = unsafe { AvRevertMmThreadCharacteristics(self.0.as_ptr()) };
        // The thread ends right after; a failure leaves nothing to undo.
        let _ = left;
    }
}

/// An event that resets itself once a wait has seen it, closed when this is
/// dropped.
struct Event(NonNull<c_void>);

impl Event {
    fn new() -> Result<Self, Fault> {
        // SAFETY: no security attributes and no name, which are allowed.
        let handle = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
        NonNull::new(handle)
            .map(Self)
            .ok_or_else(|| Fault::code("CreateEventW", last_error()))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is open, this owns it, and nothing uses it
        // after.
        let closed = unsafe { CloseHandle(self.0.as_ptr()) };
        // The handle is freed whatever the result, and nothing is left to
        // do about a failure to close it.
        let _ = closed;
    }
}

/// A COM interface of `nadir-sys`, whose object begins with a pointer to
/// its table of methods, `Methods`.
///
/// # Safety
///
/// An object of the interface begins with a pointer to a `Methods`, and a
/// `Methods` begins with an [`IUnknownVtbl`].
unsafe trait Interface {
    type Methods;
}

// SAFETY: for each, `nadir_sys::windows::wasapi` declares the object as its
// table's pointer alone, and the table with `IUnknownVtbl` first, as the
// Windows SDK's headers do.
unsafe impl Interface for IMMDeviceEnumerator {
    type Methods = IMMDeviceEnumeratorVtbl;
}

// SAFETY: as above.
unsafe impl Interface for IMMDevice {
    type Methods = IMMDeviceVtbl;
}

// SAFETY: as above.
unsafe impl Interface for IAudioClient {
    type Methods = IAudioClientVtbl;
}

// SAFETY: as above.
unsafe impl Interface for IAudioRenderClient {
    type Methods = IAudioRenderClientVtbl;
}

/// A reference to a COM object, through its interface `T`, released when
/// this is dropped.
///
/// It holds a raw pointer, so it is neither `Send` nor `Sync`: the audio
/// thread makes, uses and releases each one.
struct ComPtr<T: Interface>(NonNull<T>);

impl<T: Interface> ComPtr<T> {
    /// Takes the reference that a call gave in `raw`, or the call's fault:
    /// `result`, if it failed, or a message, if it gave no object.
    ///
    /// # Safety
    ///
    /// If `result` is a success, `raw` is null or points to a live object of
    /// the interface `T`, whose reference the caller hands over.
    unsafe fn take(call: &'static str, result: HRESULT, raw: *mut T) -> Result<Self, Fault> {
        check(call, result)?;
        NonNull::new(raw)
            .map(Self)
            .ok_or(Fault::message(call, "it gave no object"))
    }

    fn as_ptr(&self) -> *mut T {
        self.0.as_ptr()
    }

    /// The object's methods.
    fn methods(&self) -> &T::Methods {
        // SAFETY: the object lives while this reference does, and begins
        // with its table's pointer (`Interface`).
        let table = unsafe { self.0.as_ptr().cast::<*const T::Methods>().read() };
        // SAFETY: an object's table lives at least as long as the object.
        unsafe { &*table }
    }
}

impl<T: Interface> Drop for ComPtr<T> {
    fn drop(&mut self) {
        let this = self.0.as_ptr().cast::<IUnknown>();
        // SAFETY: the object is live, and its table begins with
        // `IUnknown`'s (`Interface`).
        let table = unsafe { this.cast::<*const IUnknownVtbl>().read() };
        // SAFETY: an object's table lives at least as long as the object.
        let release = unsafe { (*table).Release };
        // SAFETY: the reference is this one's, and nothing uses it after.
        // `Release` returns the references left, for debugging alone.
        let _left = unsafe { release(this) };
    }
}

/// The format asked of the device for `config`: interleaved 32-bit float
/// samples at its rate and channels, each channel on the speaker of its bit
/// of [`speakers`], in the order of the bits.
fn wave_format(config: &AudioOutputConfig) -> WAVEFORMATEXTENSIBLE {
    // 4 bytes a sample.
    let block = config.channels.saturating_mul(4);
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: config.channels,
            nSamplesPerSec: config.sample_rate,
            nAvgBytesPerSec: config.sample_rate.saturating_mul(u32::from(block)),
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: EXTENSION,
        },
        wValidBitsPerSample: 32,
        dwChannelMask: speakers(config.channels),
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

/// The speakers of `channels` channels, as Windows lays them out for that
/// many: 1, the front center; 2, the front left and right; 6, those, the
/// center, the low-frequency effects and the sides (5.1); 8, 7.1. Any other
/// count, which the config's check allows none of, has no speakers named.
fn speakers(channels: u16) -> u32 {
    match channels {
        1 => KSAUDIO_SPEAKER_MONO,
        2 => KSAUDIO_SPEAKER_STEREO,
        3 => KSAUDIO_SPEAKER_3POINT0,
        4 => KSAUDIO_SPEAKER_QUAD,
        5 => KSAUDIO_SPEAKER_5POINT0,
        6 => KSAUDIO_SPEAKER_5POINT1_SURROUND,
        7 => KSAUDIO_SPEAKER_7POINT0,
        8 => KSAUDIO_SPEAKER_7POINT1_SURROUND,
        _ => 0,
    }
}

/// The stream to the default device, set up and ready to start: stopped, if
/// it started, and released, when this is dropped.
struct Endpoint {
    renderer: ComPtr<IAudioRenderClient>,
    client: ComPtr<IAudioClient>,
    /// Declared after the stream's interfaces, so closed after them: the
    /// system signals it while the stream lives.
    event: Event,
    /// The channels of each frame, as the stream was set up with: what every
    /// write's samples are counted in.
    channels: usize,
    buffer_frames: u32,
    started: bool,
}

impl Endpoint {
    /// Opens the default device for `config`, in shared mode, with an event
    /// for each time it takes frames.
    fn open(config: &AudioOutputConfig) -> Result<(Self, Format), OpenFailure> {
        let absent = |fault| OpenFailure {
            fault,
            kind: Kind::Absent,
        };
        let failed = |fault| OpenFailure {
            fault,
            kind: Kind::of(fault),
        };
        // The first local, so dropped after the interfaces below, if this
        // fails after `SetEventHandle`.
        let event = Event::new().map_err(failed)?;

        let mut raw = ptr::null_mut();
        // SAFETY: COM runs on this thread (`run`'s `Com`); both GUIDs are
        // constants', there is no outer object, and `raw` is a place for the
        // object, of the interface the IID names.
        let result = unsafe {
            CoCreateInstance(
                &CLSID_MMDeviceEnumerator,
                ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMMDeviceEnumerator,
                &raw mut raw,
            )
        };
        // SAFETY: on success, `raw` is the `IMMDeviceEnumerator` that the
        // IID names, whose reference is this function's.
        let enumerator: ComPtr<IMMDeviceEnumerator> =
            unsafe { ComPtr::take("CoCreateInstance", result, raw.cast()) }.map_err(absent)?;

        let mut raw = ptr::null_mut();
        // SAFETY: the enumerator is live, and `raw` is a place for the
        // device.
        let result = unsafe {
            (enumerator.methods().GetDefaultAudioEndpoint)(
                enumerator.as_ptr(),
                eRender,
                eConsole,
                &raw mut raw,
            )
        };
        // SAFETY: on success, `raw` is the device, whose reference is this
        // function's.
        let device =
            unsafe { ComPtr::take("IMMDeviceEnumerator::GetDefaultAudioEndpoint", result, raw) }
                .map_err(absent)?;

        let mut raw = ptr::null_mut();
        // SAFETY: the device is live, the IID is a constant's, an
        // `IAudioClient` takes no activation parameters, and `raw` is a place
        // for it.
        let result = unsafe {
            (device.methods().Activate)(
                device.as_ptr(),
                &IID_IAudioClient,
                CLSCTX_ALL,
                ptr::null_mut(),
                &raw mut raw,
            )
        };
        // SAFETY: on success, `raw` is the `IAudioClient` that the IID
        // names, whose reference is this function's.
        let client: ComPtr<IAudioClient> =
            unsafe { ComPtr::take("IMMDevice::Activate", result, raw.cast()) }.map_err(absent)?;

        let format = wave_format(config);
        // In 100 ns units; at most 500 ms, so it fits.
        let duration = i64::from(config.latency_ms) * 10_000;
        // SAFETY: the client is live and not set up yet; the format is a
        // `WAVEFORMATEXTENSIBLE`, which begins with its `WAVEFORMATEX`, whose
        // `cbSize` covers the rest; the period is 0, as shared mode requires;
        // a null session puts the stream in the process's own.
        let result = unsafe {
            (client.methods().Initialize)(
                client.as_ptr(),
                AUDCLNT_SHAREMODE_SHARED,
                STREAM_FLAGS,
                duration,
                0,
                (&raw const format).cast(),
                ptr::null(),
            )
        };
        check("IAudioClient::Initialize", result).map_err(failed)?;

        let mut buffer_frames = 0;
        // SAFETY: the client is live and set up, and `buffer_frames` is a
        // place for the count.
        let result =
            unsafe { (client.methods().GetBufferSize)(client.as_ptr(), &raw mut buffer_frames) };
        check("IAudioClient::GetBufferSize", result).map_err(failed)?;
        if buffer_frames == 0 {
            return Err(failed(Fault::message(
                "IAudioClient::GetBufferSize",
                "it gave a buffer of no frames",
            )));
        }

        // SAFETY: the client is live and set up for an event, which lives
        // longer than it: here, as the first local, and in an `Endpoint`, as
        // its field order says.
        let result =
            unsafe { (client.methods().SetEventHandle)(client.as_ptr(), event.0.as_ptr()) };
        check("IAudioClient::SetEventHandle", result).map_err(failed)?;

        let mut raw = ptr::null_mut();
        // SAFETY: the client is live and set up, the IID is a constant's,
        // and `raw` is a place for the interface it names.
        let result = unsafe {
            (client.methods().GetService)(client.as_ptr(), &IID_IAudioRenderClient, &raw mut raw)
        };
        // SAFETY: on success, `raw` is the `IAudioRenderClient` that the IID
        // names, whose reference is this function's.
        let renderer: ComPtr<IAudioRenderClient> =
            unsafe { ComPtr::take("IAudioClient::GetService", result, raw.cast()) }
                .map_err(failed)?;

        let frames = usize::try_from(buffer_frames).expect("a u32 fits a usize on Windows");
        let endpoint = Self {
            renderer,
            client,
            event,
            channels: usize::from(config.channels),
            buffer_frames,
            started: false,
        };
        // With `AUTOCONVERTPCM`, the stream takes the format asked for, and
        // counts its buffer in its frames.
        let format = Format {
            sample_rate: config.sample_rate,
            channels: config.channels,
            buffer_frames: frames,
        };
        Ok((endpoint, format))
    }
}

impl Endpoint {
    /// The frames in the buffer that the device has not played yet.
    fn padding(&self) -> Result<u32, Fault> {
        let mut padding = 0;
        // SAFETY: the client is live and set up, and `padding` is a place
        // for the count.
        let result = unsafe {
            (self.client.methods().GetCurrentPadding)(self.client.as_ptr(), &raw mut padding)
        };
        check("IAudioClient::GetCurrentPadding", result)?;
        Ok(padding)
    }
}

impl Device for Endpoint {
    fn room(&mut self) -> Result<usize, Fault> {
        let room = self.buffer_frames.saturating_sub(self.padding()?);
        Ok(usize::try_from(room).expect("a u32 fits a usize on Windows"))
    }

    fn write(&mut self, samples: &[f32]) -> Result<bool, Fault> {
        let frames = samples.len() / self.channels;
        if frames == 0 {
            return Ok(false);
        }
        let samples = &samples[..frames * self.channels];
        // Read again: the render may have taken long enough for the device
        // to play out what the wake found.
        let ran_dry = self.padding()? == 0;
        let Ok(count) = u32::try_from(frames) else {
            return Err(Fault::message(
                "IAudioRenderClient::GetBuffer",
                "more frames were asked for than a buffer holds",
            ));
        };
        let mut data = ptr::null_mut();
        // SAFETY: the stream is live and set up, and `data` is a place for
        // the room's address. Asking for more than the room fails, and does
        // no harm.
        let result = unsafe {
            (self.renderer.methods().GetBuffer)(self.renderer.as_ptr(), count, &raw mut data)
        };
        check("IAudioRenderClient::GetBuffer", result)?;
        if data.is_null() {
            return Err(Fault::message(
                "IAudioRenderClient::GetBuffer",
                "it gave no room",
            ));
        }
        // SAFETY: `GetBuffer` gave room for `count` frames of the stream's
        // format: `channels` 4-byte floats each, so `size_of_val(samples)`
        // bytes, which do not overlap `samples`. A byte copy needs no
        // alignment, and `f32` is a little-endian IEEE float here, as the
        // stream's float subformat is.
        unsafe {
            ptr::copy_nonoverlapping(
                samples.as_ptr().cast::<u8>(),
                data,
                mem::size_of_val(samples),
            );
        };
        // SAFETY: the stream is live, and the `count` frames since
        // `GetBuffer` are written.
        let result =
            unsafe { (self.renderer.methods().ReleaseBuffer)(self.renderer.as_ptr(), count, 0) };
        check("IAudioRenderClient::ReleaseBuffer", result)?;
        Ok(ran_dry)
    }

    fn start(&mut self) -> Result<(), Fault> {
        // SAFETY: the client is live and set up.
        let result = unsafe { (self.client.methods().Start)(self.client.as_ptr()) };
        check("IAudioClient::Start", result)?;
        self.started = true;
        Ok(())
    }

    fn wait(&mut self, ms: u32) -> Result<(), Fault> {
        match WaitForSingleObject(self.event.0.as_ptr(), ms) {
            WAIT_OBJECT_0 | WAIT_TIMEOUT => Ok(()),
            _ => Err(Fault::code("WaitForSingleObject", last_error())),
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: the client is live and set up.
            let result = unsafe { (self.client.methods().Stop)(self.client.as_ptr()) };
            // The stream is released next whatever this gives, as when its
            // device is gone.
            let _ = result;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use nadir_core::log;

    use super::*;

    /// A small buffer, of 16 frames.
    const FORMAT: Format = Format {
        sample_rate: 48_000,
        channels: 2,
        buffer_frames: 16,
    };

    /// Retries and stalls that tests can count in milliseconds.
    const FAST: Timing = Timing {
        retry: Duration::from_millis(10),
        wait_ms: 20,
        stall: Duration::from_millis(100),
        open_wait: Duration::from_millis(100),
        join_wait: Duration::from_millis(100),
    };

    /// A clock that moves only when it is slept on, or moved.
    struct FakeClock {
        start: Instant,
        now: Mutex<Instant>,
    }

    impl FakeClock {
        fn new() -> Arc<Self> {
            let start = Instant::now();
            Arc::new(Self {
                start,
                now: Mutex::new(start),
            })
        }

        fn advance(&self, by: Duration) {
            *self.now.lock().expect("no test panics while holding it") += by;
        }

        /// The time since the clock was made.
        fn elapsed(&self) -> Duration {
            self.now() - self.start
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            *self.now.lock().expect("no test panics while holding it")
        }

        fn sleep_until(&self, deadline: Instant) {
            let mut now = self.now.lock().expect("no test panics while holding it");
            *now = (*now).max(deadline);
        }
    }

    /// What happened, in order.
    #[derive(Clone, Debug, PartialEq)]
    enum Seen {
        /// The `n`th render, of so many samples.
        Render(usize, usize),
        Underrun,
        /// A write of so many frames.
        Wrote(usize),
        Start,
        Wait,
    }

    type Log = Arc<Mutex<Vec<Seen>>>;

    fn seen(log: &Log) -> Vec<Seen> {
        log.lock().expect("no test panics while holding it").clone()
    }

    fn note(log: &Log, seen: Seen) {
        log.lock()
            .expect("no test panics while holding it")
            .push(seen);
    }

    /// How many renders `log` has.
    fn renders(log: &Log) -> usize {
        seen(log)
            .iter()
            .filter(|seen| matches!(seen, Seen::Render(..)))
            .count()
    }

    /// A render that writes the `n`th render's `i`th sample as
    /// `n * 1000 + i`, and notes each call.
    struct Counting {
        renders: usize,
        log: Log,
    }

    /// The samples of the `n`th render of `len` samples.
    fn rendered(n: usize, len: usize) -> Vec<f32> {
        (0..len).map(|i| (n * 1000 + i) as f32).collect()
    }

    impl AudioRender for Counting {
        fn render(&mut self, out: &mut [f32], channels: u16, sample_rate: u32) {
            assert_eq!((channels, sample_rate), (2, 48_000));
            for (i, sample) in out.iter_mut().enumerate() {
                *sample = (self.renders * 1000 + i) as f32;
            }
            note(&self.log, Seen::Render(self.renders, out.len()));
            self.renders += 1;
        }

        fn underrun(&mut self) {
            note(&self.log, Seen::Underrun);
        }
    }

    /// What the fake device does at the next wake.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// `room` finds so many frames, and the calls after it succeed.
        Room(usize),
        /// `room` finds so many frames, and the write finds the buffer
        /// empty: the device ran out while the wake or the render was late.
        RanDry(usize),
        /// `room` fails.
        RoomFails,
        /// `room` finds so many frames, and the write fails.
        WriteFails(usize),
        /// `room` finds so many frames, and the wait after the write fails.
        WaitFails(usize),
    }

    /// A device that follows a script, a step a wake, then stops the loop.
    /// Its failures are messages that name the test, so that each test finds
    /// its own lines in the log, which the tests share.
    struct Fake {
        name: &'static str,
        steps: VecDeque<Step>,
        /// The step of this wake.
        step: Option<Step>,
        start_fails: bool,
        written: Arc<Mutex<Vec<f32>>>,
        log: Log,
        stop: Arc<AtomicBool>,
        clock: Arc<FakeClock>,
        closed: Arc<AtomicBool>,
    }

    impl Fake {
        fn new(steps: &[Step], test: &Test) -> Self {
            Self {
                name: test.name,
                steps: steps.iter().copied().collect(),
                step: None,
                start_fails: false,
                written: Arc::default(),
                log: Arc::clone(&test.log),
                stop: Arc::clone(&test.stop),
                clock: Arc::clone(&test.clock),
                closed: Arc::default(),
            }
        }

        fn fails(&self, call: &'static str) -> Fault {
            Fault::message(call, self.name)
        }
    }

    impl Device for Fake {
        fn room(&mut self) -> Result<usize, Fault> {
            let step = self
                .steps
                .pop_front()
                .expect("the loop stops when the script ends");
            if self.steps.is_empty() {
                self.stop.store(true, Ordering::Relaxed);
            }
            self.step = Some(step);
            match step {
                Step::Room(frames)
                | Step::RanDry(frames)
                | Step::WriteFails(frames)
                | Step::WaitFails(frames) => Ok(frames),
                Step::RoomFails => Err(self.fails("IAudioClient::GetCurrentPadding")),
            }
        }

        fn write(&mut self, samples: &[f32]) -> Result<bool, Fault> {
            if matches!(self.step, Some(Step::WriteFails(_))) {
                return Err(self.fails("IAudioRenderClient::ReleaseBuffer"));
            }
            self.written
                .lock()
                .expect("no test panics while holding it")
                .extend_from_slice(samples);
            note(&self.log, Seen::Wrote(samples.len() / 2));
            Ok(matches!(self.step, Some(Step::RanDry(_))))
        }

        fn start(&mut self) -> Result<(), Fault> {
            if self.start_fails {
                return Err(self.fails("IAudioClient::Start"));
            }
            note(&self.log, Seen::Start);
            Ok(())
        }

        fn wait(&mut self, ms: u32) -> Result<(), Fault> {
            if matches!(self.step, Some(Step::WaitFails(_))) {
                return Err(self.fails("WaitForSingleObject"));
            }
            note(&self.log, Seen::Wait);
            self.clock.advance(Duration::from_millis(u64::from(ms)));
            Ok(())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.closed.store(true, Ordering::Relaxed);
        }
    }

    /// What one test's loop shares.
    struct Test {
        name: &'static str,
        log: Log,
        stop: Arc<AtomicBool>,
        buffer_frames: Arc<AtomicUsize>,
        clock: Arc<FakeClock>,
    }

    impl Test {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                log: Log::default(),
                stop: Arc::default(),
                buffer_frames: Arc::default(),
                clock: FakeClock::new(),
            }
        }

        /// Runs the loop on this thread, from `device`, until it stops.
        fn run(
            &self,
            device: Option<(Fake, Format)>,
            nominal: Format,
            reopen: impl FnMut() -> Option<(Fake, Format)>,
            timing: Timing,
        ) {
            play(
                device,
                nominal,
                reopen,
                &mut Counting {
                    renders: 0,
                    log: Arc::clone(&self.log),
                },
                &Shared {
                    stop: &self.stop,
                    buffer_frames: &self.buffer_frames,
                },
                timing,
                &*self.clock,
            );
        }

        /// Runs `device` with a `reopen` that stops the loop.
        fn run_until_lost(&self, device: Fake) {
            let stop = Arc::clone(&self.stop);
            let reopen = || {
                stop.store(true, Ordering::Relaxed);
                None
            };
            self.run(Some((device, FORMAT)), FORMAT, reopen, FAST);
        }
    }

    /// Whether the log's last records include a line that contains `text`.
    fn logged(text: &str) -> bool {
        log::tail(log::RING_CAPACITY)
            .iter()
            .any(|line| line.contains(text))
    }

    fn samples_of(written: &Arc<Mutex<Vec<f32>>>) -> Vec<f32> {
        written
            .lock()
            .expect("no test panics while holding it")
            .clone()
    }

    #[test]
    fn the_buffer_is_filled_then_started_then_each_wake_s_room_is_rendered() {
        let test = Test::new("room");
        let device = Fake::new(&[Step::Room(16), Step::Room(4), Step::Room(6)], &test);
        let (out, closed) = (Arc::clone(&device.written), Arc::clone(&device.closed));
        test.run_until_lost(device);

        assert_eq!(
            seen(&test.log),
            [
                Seen::Render(0, 32),
                Seen::Wrote(16),
                Seen::Start,
                Seen::Wait,
                Seen::Render(1, 8),
                Seen::Wrote(4),
                Seen::Wait,
                Seen::Render(2, 12),
                Seen::Wrote(6),
                Seen::Wait,
            ]
        );
        assert_eq!(
            samples_of(&out),
            [rendered(0, 32), rendered(1, 8), rendered(2, 12)].concat()
        );
        assert!(closed.load(Ordering::Relaxed), "the device is released");
        // While it played, the stream had its buffer.
        assert_eq!(test.buffer_frames.load(Ordering::Relaxed), 16);
    }

    #[test]
    fn a_write_that_finds_the_buffer_empty_is_an_underrun_told_before_the_next_render() {
        let test = Test::new("underrun");
        let steps = [
            Step::RanDry(16),
            Step::Room(4),
            Step::RanDry(16),
            Step::Room(4),
        ];
        let device = Fake::new(&steps, &test);
        let out = Arc::clone(&device.written);
        test.run_until_lost(device);

        assert_eq!(
            seen(&test.log),
            [
                // The first fill, before the start, is no underrun.
                Seen::Render(0, 32),
                Seen::Wrote(16),
                Seen::Start,
                Seen::Wait,
                Seen::Render(1, 8),
                Seen::Wrote(4),
                Seen::Wait,
                Seen::Render(2, 32),
                Seen::Wrote(16),
                // Before the next render, as the trait promises.
                Seen::Underrun,
                Seen::Wait,
                Seen::Render(3, 8),
                Seen::Wrote(4),
                Seen::Wait,
            ]
        );
        assert_eq!(
            samples_of(&out),
            [
                rendered(0, 32),
                rendered(1, 8),
                rendered(2, 32),
                rendered(3, 8)
            ]
            .concat()
        );
    }

    #[test]
    fn a_wake_with_no_room_renders_nothing_and_waits_again() {
        let test = Test::new("no-room");
        let steps = [Step::Room(16), Step::Room(0), Step::Room(0), Step::Room(4)];
        test.run_until_lost(Fake::new(&steps, &test));

        assert_eq!(
            seen(&test.log),
            [
                Seen::Render(0, 32),
                Seen::Wrote(16),
                Seen::Start,
                Seen::Wait,
                Seen::Wait,
                Seen::Wait,
                Seen::Render(1, 8),
                Seen::Wrote(4),
                Seen::Wait,
            ]
        );
    }

    #[test]
    fn room_past_the_buffer_is_held_to_the_buffer() {
        let test = Test::new("too-much-room");
        let steps = [Step::Room(16), Step::Room(40)];
        test.run_until_lost(Fake::new(&steps, &test));

        assert_eq!(
            seen(&test.log)[4..],
            [Seen::Render(1, 32), Seen::Wrote(16), Seen::Wait]
        );
    }

    #[test]
    fn a_device_that_takes_nothing_is_lost_once_the_stall_has_passed() {
        let test = Test::new("stalled");
        let mut steps = vec![Step::Room(16)];
        steps.extend([Step::Room(0); 10]);
        let device = Fake::new(&steps, &test);
        let closed = Arc::clone(&device.closed);
        let stop = Arc::clone(&test.stop);
        let reopen = || {
            stop.store(true, Ordering::Relaxed);
            None
        };
        // A stall of this test's own, which names it in the log.
        let timing = Timing {
            stall: Duration::from_millis(120),
            ..FAST
        };
        test.run(Some((device, FORMAT)), FORMAT, reopen, timing);

        // The first fill, then waits of 20 ms until 120 ms had passed
        // without a frame taken: six of them.
        let log = seen(&test.log);
        let waits = log.iter().filter(|seen| **seen == Seen::Wait).count();
        assert_eq!(waits, 6, "{log:?}");
        assert!(closed.load(Ordering::Relaxed), "the device is released");
        assert!(logged(
            "the audio device stopped: it took no frames for 0.12 s. Trying to open it again \
             every 0.01 s"
        ));
    }

    #[test]
    fn a_device_that_takes_frames_now_and_then_is_never_stalled() {
        let test = Test::new("slow-taker");
        // After the first fill, 20 wakes of 20 ms, four times the stall,
        // of which every other one finds room.
        let mut steps = vec![Step::Room(16)];
        for _ in 0..10 {
            steps.extend([Step::Room(0), Step::Room(4)]);
        }
        let lost = Arc::new(AtomicBool::new(false));
        let reopen = {
            let (lost, stop) = (Arc::clone(&lost), Arc::clone(&test.stop));
            move || {
                lost.store(true, Ordering::Relaxed);
                stop.store(true, Ordering::Relaxed);
                None
            }
        };
        test.run(
            Some((Fake::new(&steps, &test), FORMAT)),
            FORMAT,
            reopen,
            FAST,
        );

        let log = seen(&test.log);
        let writes = log
            .iter()
            .filter(|seen| matches!(seen, Seen::Wrote(_)))
            .count();
        assert_eq!(writes, 11, "{log:?}");
        assert!(!lost.load(Ordering::Relaxed), "the device was never lost");
        assert_eq!(test.clock.elapsed(), Duration::from_millis(420));
    }

    #[test]
    fn a_stop_is_seen_after_the_wait_in_which_it_comes() {
        let test = Test::new("stop-while-full");
        // The script's last wake stops the loop, and the wait after it is
        // the last.
        let steps = [Step::Room(16), Step::Room(0), Step::Room(0)];
        test.run_until_lost(Fake::new(&steps, &test));

        assert_eq!(
            seen(&test.log),
            [
                Seen::Render(0, 32),
                Seen::Wrote(16),
                Seen::Start,
                Seen::Wait,
                Seen::Wait,
                Seen::Wait
            ]
        );
    }

    /// Runs `device`, which fails at its second wake or its start, until it
    /// is lost, and returns what happened.
    fn lost(test: &Test, device: Fake) -> Vec<Seen> {
        let closed = Arc::clone(&device.closed);
        let stop = Arc::clone(&test.stop);
        let buffer_frames = Arc::clone(&test.buffer_frames);
        let reopen = || {
            assert!(
                closed.load(Ordering::Relaxed),
                "the lost device is released"
            );
            assert_eq!(buffer_frames.load(Ordering::Relaxed), 0, "no latency");
            stop.store(true, Ordering::Relaxed);
            None
        };
        test.run(Some((device, FORMAT)), FORMAT, reopen, FAST);
        seen(&test.log)
    }

    /// The first fill, its start and its wait.
    const FIRST_FILL: [Seen; 4] = [
        Seen::Render(0, 32),
        Seen::Wrote(16),
        Seen::Start,
        Seen::Wait,
    ];

    #[test]
    fn a_padding_that_fails_loses_the_device_and_is_named() {
        let test = Test::new("padding-fails");
        // A step after the failure, so that the script does not end there.
        let steps = [Step::Room(16), Step::RoomFails, Step::Room(4)];
        let log = lost(&test, Fake::new(&steps, &test));

        assert_eq!(log[..4], FIRST_FILL);
        // Then renders in time while there is no device.
        assert!(log[4..].iter().all(|seen| matches!(seen, Seen::Render(..))));
        assert!(logged(
            "the audio device stopped: IAudioClient::GetCurrentPadding failed: padding-fails. \
             Trying to open it again every 0.01 s"
        ));
    }

    #[test]
    fn a_write_that_fails_loses_the_device_and_is_named() {
        let test = Test::new("write-fails");
        let steps = [Step::Room(16), Step::WriteFails(4), Step::Room(4)];
        let log = lost(&test, Fake::new(&steps, &test));

        assert_eq!(log[..5], [&FIRST_FILL[..], &[Seen::Render(1, 8)]].concat());
        assert!(logged(
            "the audio device stopped: IAudioRenderClient::ReleaseBuffer failed: write-fails."
        ));
    }

    #[test]
    fn a_start_that_fails_loses_the_device_and_is_named() {
        let test = Test::new("start-fails");
        let mut device = Fake::new(&[Step::Room(16), Step::Room(4)], &test);
        device.start_fails = true;
        let log = lost(&test, device);

        assert_eq!(log[..2], [Seen::Render(0, 32), Seen::Wrote(16)]);
        assert!(log[2..].iter().all(|seen| matches!(seen, Seen::Render(..))));
        assert!(logged(
            "the audio device stopped: IAudioClient::Start failed: start-fails."
        ));
    }

    #[test]
    fn a_wait_that_fails_loses_the_device_and_is_named() {
        let test = Test::new("wait-fails");
        let steps = [Step::Room(16), Step::WaitFails(4), Step::Room(4)];
        let log = lost(&test, Fake::new(&steps, &test));

        assert_eq!(
            log[..6],
            [&FIRST_FILL[..], &[Seen::Render(1, 8), Seen::Wrote(4)]].concat()
        );
        assert!(logged(
            "the audio device stopped: WaitForSingleObject failed: wait-fails."
        ));
    }

    /// 192 frames, whose quarter, rendered while there is no device, is
    /// 1 ms.
    const MILLISECOND: Format = Format {
        sample_rate: 48_000,
        channels: 2,
        buffer_frames: 192,
    };

    #[test]
    fn a_lost_device_keeps_time_and_is_tried_every_retry_until_it_opens() {
        let test = Test::new("lost");
        let lost = Fake::new(&[Step::Room(192), Step::RoomFails, Step::Room(4)], &test);
        let closed = Arc::clone(&lost.closed);
        let mut tries = Vec::new();
        let reopen = || {
            assert!(
                closed.load(Ordering::Relaxed),
                "the lost device is released"
            );
            assert_eq!(test.buffer_frames.load(Ordering::Relaxed), 0, "no latency");
            tries.push((test.clock.elapsed(), renders(&test.log)));
            if tries.len() < 3 {
                return None;
            }
            let device = Fake::new(&[Step::Room(32), Step::Room(8)], &test);
            // A device that opens again may have another buffer.
            Some((
                device,
                Format {
                    buffer_frames: 32,
                    ..FORMAT
                },
            ))
        };
        test.run(Some((lost, MILLISECOND)), MILLISECOND, reopen, FAST);

        // Lost at 20 ms, after the first fill and its wait: then a render a
        // millisecond, and a try every 10.
        let ms = Duration::from_millis;
        assert_eq!(tries, [(ms(30), 11), (ms(40), 21), (ms(50), 31)]);
        assert!(logged(
            "the audio device stopped: IAudioClient::GetCurrentPadding failed: lost. Trying to \
             open it again every 0.01 s"
        ));
        // The device that opened again plays its own buffer.
        let log = seen(&test.log);
        assert_eq!(
            log[log.len() - 7..],
            [
                Seen::Render(31, 64),
                Seen::Wrote(32),
                Seen::Start,
                Seen::Wait,
                Seen::Render(32, 16),
                Seen::Wrote(8),
                Seen::Wait,
            ]
        );
        assert_eq!(test.buffer_frames.load(Ordering::Relaxed), 32);
    }

    #[test]
    fn a_slow_try_loses_only_the_periods_it_took() {
        let test = Test::new("slow");
        // A step after the failure, so that the script does not end there.
        let lost = Fake::new(&[Step::RoomFails, Step::Room(48)], &test);
        let mut tries = Vec::new();
        let reopen = || {
            tries.push((test.clock.elapsed(), renders(&test.log)));
            // Each try takes 5.5 ms.
            test.clock.advance(Duration::from_micros(5_500));
            if tries.len() == 2 {
                test.stop.store(true, Ordering::Relaxed);
            }
            None
        };
        test.run(Some((lost, MILLISECOND)), MILLISECOND, reopen, FAST);

        // Lost before any render: then a render a millisecond, and the
        // first try at 10 ms, which ends at 15.5 ms. The render after it is
        // behind, so it does not wait, and the clock starts again from it:
        // the next try is at 25.5 ms, 11 renders later. Of the 15.5 periods
        // since the first try, the 4.5 that the slow try took are lost, and
        // no more.
        let ms = |ms: f64| Duration::from_secs_f64(ms / 1000.0);
        assert_eq!(tries, [(ms(10.0), 10), (ms(25.5), 21)]);
    }

    #[test]
    fn a_stream_with_no_device_at_the_start_keeps_time_until_one_opens() {
        let test = Test::new("absent");
        let mut tries = 0;
        let reopen = || {
            tries += 1;
            (tries == 2).then(|| (Fake::new(&[Step::Room(192)], &test), MILLISECOND))
        };
        test.run(None, MILLISECOND, reopen, FAST);

        // Twenty renders of a quarter of the buffer while there was none,
        // then the device's first fill.
        let log = seen(&test.log);
        assert_eq!(log.len(), 24, "{log:?}");
        assert!(
            log[..20]
                .iter()
                .enumerate()
                .all(|(n, seen)| *seen == Seen::Render(n, 96)),
            "{log:?}"
        );
        assert_eq!(
            log[20..],
            [
                Seen::Render(20, 384),
                Seen::Wrote(192),
                Seen::Start,
                Seen::Wait
            ]
        );
        assert_eq!(tries, 2);
    }

    /// Counts renders, and stops the loop at its `at`th.
    struct StopAt {
        renders: usize,
        at: usize,
        stop: Arc<AtomicBool>,
    }

    impl AudioRender for StopAt {
        fn render(&mut self, _out: &mut [f32], _channels: u16, _sample_rate: u32) {
            self.renders += 1;
            if self.renders == self.at {
                self.stop.store(true, Ordering::Relaxed);
            }
        }

        fn underrun(&mut self) {}
    }

    #[test]
    fn a_stop_while_there_is_no_device_ends_the_loop_at_that_period() {
        let test = Test::new("stop-lost");
        let mut render = StopAt {
            renders: 0,
            at: 5,
            stop: Arc::clone(&test.stop),
        };
        let mut tries = 0;
        play(
            None,
            MILLISECOND,
            || -> Option<(Fake, Format)> {
                tries += 1;
                None
            },
            &mut render,
            &Shared {
                stop: &test.stop,
                buffer_frames: &test.buffer_frames,
            },
            FAST,
            &*test.clock,
        );

        // Five periods of 1 ms, before the first try at 10.
        assert_eq!((render.renders, tries), (5, 0));
        assert_eq!(test.clock.elapsed(), Duration::from_millis(5));
    }

    #[cfg(feature = "dev")]
    #[test]
    fn a_wake_allocates_and_frees_nothing_even_with_underruns_and_waits() {
        use crate::{AllocCounts, thread_alloc_counts};

        /// Notes the counts at its first and last render, and nothing else.
        struct Quiet {
            first: Option<AllocCounts>,
            last: Option<AllocCounts>,
            underruns: usize,
        }

        impl AudioRender for Quiet {
            fn render(&mut self, _out: &mut [f32], _channels: u16, _sample_rate: u32) {
                let now = thread_alloc_counts();
                if self.first.is_none() {
                    self.first = Some(now);
                }
                self.last = Some(now);
            }

            fn underrun(&mut self) {
                self.underruns += 1;
            }
        }

        /// Has room for a quarter of the buffer at most wakes, none at
        /// every third, and the whole buffer, an underrun, at every third
        /// after it.
        struct Steady {
            wakes: usize,
            stop: Arc<AtomicBool>,
        }

        impl Device for Steady {
            fn room(&mut self) -> Result<usize, Fault> {
                self.wakes += 1;
                // A loop that missed the stop fails here, rather than
                // spinning forever.
                assert!(self.wakes <= 3_000, "the loop ran past its stop");
                if self.wakes == 3_000 {
                    self.stop.store(true, Ordering::Relaxed);
                }
                Ok(match self.wakes % 3 {
                    0 => 0,
                    1 => FORMAT.buffer_frames,
                    _ => FORMAT.buffer_frames / 4,
                })
            }

            /// Ran dry before each whole buffer.
            fn write(&mut self, samples: &[f32]) -> Result<bool, Fault> {
                Ok(samples.len() == FORMAT.samples())
            }

            fn start(&mut self) -> Result<(), Fault> {
                Ok(())
            }

            fn wait(&mut self, _ms: u32) -> Result<(), Fault> {
                Ok(())
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let buffer_frames = AtomicUsize::new(0);
        let device = Steady {
            wakes: 0,
            stop: Arc::clone(&stop),
        };
        let mut render = Quiet {
            first: None,
            last: None,
            underruns: 0,
        };
        play(
            Some((device, FORMAT)),
            FORMAT,
            || -> Option<(Steady, Format)> { unreachable!("the device is never lost") },
            &mut render,
            &Shared {
                stop: &stop,
                buffer_frames: &buffer_frames,
            },
            TIMING,
            &Wall,
        );

        // Every whole buffer after the first fill.
        assert_eq!(render.underruns, 999);
        let (Some(first), Some(last)) = (render.first, render.last) else {
            panic!("nothing was rendered");
        };
        let counts = last.since(first);
        assert_eq!((counts.allocations, counts.deallocations), (0, 0));
    }

    #[test]
    fn a_stream_s_drop_waits_for_its_thread_only_so_long() {
        let stop = Arc::new(AtomicBool::new(false));
        let (done, finished) = mpsc::channel::<()>();
        let (release, held) = mpsc::channel::<()>();
        let (ended, thread_ended) = mpsc::channel();
        // A thread that does not look at the stop, as one held in a call: it
        // ends when the test lets it, or after 10 s, and says which.
        let thread = thread::spawn(move || {
            let _done = done;
            let released = held.recv_timeout(Duration::from_secs(10)).is_ok();
            // The test waits on the receiver.
            let _ = ended.send(released);
        });
        let stream = Stream {
            stop: Arc::clone(&stop),
            thread: Some(thread),
            finished: Mutex::new(finished),
            buffer_frames: Arc::default(),
            sample_rate: 48_000,
            join_wait: Duration::from_millis(50),
        };
        let dropped = Instant::now();
        drop(stream);
        let took = dropped.elapsed();

        assert!(stop.load(Ordering::Relaxed));
        // It waited its limit, then left the thread, which the test holds.
        assert!(took >= Duration::from_millis(50), "{took:?}");
        assert_eq!(thread_ended.try_recv(), Err(mpsc::TryRecvError::Empty));
        assert!(logged(
            "the audio thread did not stop within 0.05 s: it is left to end with the process"
        ));
        release.send(()).expect("the thread waits for it");
        assert_eq!(
            thread_ended.recv_timeout(Duration::from_secs(10)),
            Ok(true),
            "the thread ended when the test let it go"
        );
    }

    #[test]
    fn a_refused_format_is_told_once_until_it_changes() {
        let refused = OpenFailure {
            fault: Fault::code("IAudioClient::Initialize", AUDCLNT_E_UNSUPPORTED_FORMAT),
            kind: Kind::Refused,
        };
        let other = OpenFailure {
            fault: Fault::message(
                "IAudioClient::GetBufferSize",
                "it gave a buffer of no frames",
            ),
            kind: Kind::Refused,
        };
        let absent = OpenFailure {
            fault: Fault::code("IAudioClient::Initialize", AUDCLNT_E_DEVICE_INVALIDATED),
            kind: Kind::Absent,
        };
        let mut last = None;
        let told: Vec<bool> = [refused, refused, other, other, absent, absent, refused]
            .into_iter()
            .map(|failure| is_new_refusal(&mut last, failure))
            .collect();
        // A device that is not there is told once, at the start or the loss.
        assert_eq!(told, [true, false, true, false, false, false, true]);
    }

    #[test]
    fn a_device_gone_held_or_out_of_reach_is_absent_and_any_other_failure_a_refusal() {
        let kind = |failure| {
            Kind::of(Fault {
                call: "IAudioClient::Initialize",
                failure,
            })
        };
        for error in ABSENT {
            assert_eq!(kind(Failure::Code(error)), Kind::Absent, "{error:#x}");
        }
        let invalid_argument = 0x8007_0057_u32.cast_signed();
        for failure in [
            Failure::Code(AUDCLNT_E_UNSUPPORTED_FORMAT),
            Failure::Code(invalid_argument),
            Failure::Message("it gave a buffer of no frames"),
        ] {
            assert_eq!(kind(failure), Kind::Refused, "{failure:?}");
        }
    }

    #[test]
    fn the_nominal_format_is_the_latency_asked_for() {
        let config = AudioOutputConfig::default();
        let format = Format::nominal(&config);
        assert_eq!(
            format,
            Format {
                sample_rate: 48_000,
                channels: 2,
                buffer_frames: 1_440,
            }
        );
        assert_eq!(format.samples(), 2_880);
        assert_eq!(format.period_frames(), 360);
        assert_eq!(
            format.time_of(format.period_frames()),
            Duration::from_micros(7_500)
        );
    }

    #[test]
    fn the_format_asked_for_is_float_at_the_config_s_rate_and_channels() {
        let config = AudioOutputConfig {
            sample_rate: 44_100,
            channels: 6,
            latency_ms: 40,
        };
        let format = wave_format(&config);
        // Copied out of the packed struct before they are compared.
        let (tag, channels, rate, bytes, block, bits, size) = (
            format.Format.wFormatTag,
            format.Format.nChannels,
            format.Format.nSamplesPerSec,
            format.Format.nAvgBytesPerSec,
            format.Format.nBlockAlign,
            format.Format.wBitsPerSample,
            format.Format.cbSize,
        );
        assert_eq!(
            (tag, channels, rate, bytes, block, bits, size),
            (0xFFFE, 6, 44_100, 44_100 * 24, 24, 32, 22)
        );
        let (valid, mask, subformat) = (
            format.wValidBitsPerSample,
            format.dwChannelMask,
            format.SubFormat,
        );
        assert_eq!(
            (valid, mask, subformat),
            (32, 0x60F, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT)
        );
    }

    #[test]
    fn each_channel_count_names_as_many_speakers() {
        for channels in 1..=8 {
            assert_eq!(speakers(channels).count_ones(), u32::from(channels));
        }
        // Front left and right, in that order, for stereo.
        assert_eq!(speakers(2), 0b11);
        assert_eq!(speakers(0), 0);
        assert_eq!(speakers(9), 0);
    }

    #[test]
    fn wasapi_s_own_errors_are_named_and_the_rest_are_the_system_s() {
        assert_eq!(
            describe(AUDCLNT_E_DEVICE_INVALIDATED),
            "the device was unplugged, disabled or reconfigured (AUDCLNT_E_DEVICE_INVALIDATED, \
             0x88890004)"
        );
        assert_eq!(
            describe(AUDCLNT_E_UNSUPPORTED_FORMAT),
            "the device does not take the format, even converted (AUDCLNT_E_UNSUPPORTED_FORMAT, \
             0x88890008)"
        );
        // The system's text is in its language: only its shape is the same.
        let not_found = describe(nadir_sys::windows::wasapi::E_NOTFOUND);
        assert!(not_found.ends_with(". (0x80070490)"), "{not_found}");
        assert!(!not_found.contains("os error"), "{not_found}");
        // A code the system has no text for.
        assert_eq!(describe(0x1234_5678), "error 0x12345678");
    }

    #[test]
    fn a_win32_error_becomes_an_hresult_of_the_win32_facility() {
        assert_eq!(from_win32(0), 0);
        // `ERROR_INVALID_HANDLE`.
        assert_eq!(from_win32(6), 0x8007_0006_u32.cast_signed());
        // A code that is an `HRESULT` already stays one.
        assert_eq!(from_win32(E_POINTER), E_POINTER);
    }

    /// `winerror.h`: `#define E_POINTER _HRESULT_TYPEDEF_(0x80004003L)`
    const E_POINTER: HRESULT = 0x8000_4003_u32.cast_signed();

    #[test]
    fn a_failed_call_reads_as_the_platform_s_error() {
        let fault = Fault::code("IAudioClient::Initialize", AUDCLNT_E_UNSUPPORTED_FORMAT);
        assert_eq!(fault.to_string(), fault.into_error().to_string());
        assert_eq!(
            Fault::message(
                "IAudioClient::GetBufferSize",
                "it gave a buffer of no frames"
            )
            .to_string(),
            "IAudioClient::GetBufferSize failed: it gave a buffer of no frames"
        );
    }
}

/// The tests that open the system's default output device (feature
/// `headless-test`). Those that hold with a device or without run anywhere,
/// as on CI's runners, which have none; the ignored ones need a device, to
/// which they play silence.
#[cfg(all(test, feature = "headless-test"))]
mod device_tests {
    use nadir_core::log;

    use super::*;
    use crate::open_audio;

    /// Silence, counting the frames rendered, and panicking at a render, if
    /// asked.
    struct Silence {
        frames: Arc<AtomicUsize>,
        renders: Arc<AtomicUsize>,
        panic_at: Option<usize>,
    }

    impl Silence {
        fn new() -> Self {
            Self {
                frames: Arc::default(),
                renders: Arc::default(),
                panic_at: None,
            }
        }
    }

    impl AudioRender for Silence {
        fn render(&mut self, out: &mut [f32], channels: u16, sample_rate: u32) {
            assert_eq!((channels, sample_rate), (2, 48_000));
            let renders = self.renders.fetch_add(1, Ordering::Relaxed);
            assert_ne!(Some(renders), self.panic_at, "the test's render panics");
            out.fill(0.0);
            self.frames.fetch_add(out.len() / 2, Ordering::Relaxed);
        }

        fn underrun(&mut self) {}
    }

    #[test]
    fn a_stream_renders_with_a_device_or_without_one_but_never_ahead_of_the_wall() {
        let render = Silence::new();
        let frames = Arc::clone(&render.frames);
        let stream = open_audio(&AudioOutputConfig::default(), Box::new(render))
            .unwrap_or_else(|error| panic!("{error}"));
        let started = Instant::now();
        let before = frames.load(Ordering::Relaxed);
        // Half a second of frames, or 10 s, should the machine hold the
        // audio thread back that long.
        let deadline = started + Duration::from_secs(10);
        let mut rendered = 0;
        while rendered < 24_000 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            rendered = frames.load(Ordering::Relaxed) - before;
        }
        // Read after the last count, so that the span holds every frame
        // counted: a delay can only lengthen it.
        let elapsed = started.elapsed();
        let latency = stream.latency();
        drop(stream);

        assert!(
            rendered >= 24_000,
            "{rendered} frames in {elapsed:?}: the stream stopped rendering"
        );
        // No more frames than the span plays, plus a buffer of the device's,
        // or of 30 ms without one, and 0.1 s: the system's audio engine
        // takes frames out of the buffer a period (about 10 ms) at a time,
        // so room can come before the frames in it have played. Too few
        // frames is no failure here, as a busy machine can hold the thread
        // back; the tests on a fake clock check that the loop keeps time.
        let played = elapsed.as_secs_f64() * 48_000.0;
        let buffer = latency.unwrap_or(Duration::from_millis(30)).as_secs_f64() * 48_000.0;
        assert!(
            rendered as f64 <= played + buffer + 0.1 * 48_000.0,
            "{rendered} frames in {elapsed:?}, with a latency of {latency:?}"
        );
        // A device's buffer holds at least the 30 ms asked for: 1,440 frames.
        if let Some(latency) = latency {
            let frames = (latency.as_secs_f64() * 48_000.0).round();
            assert!(frames >= 1_440.0, "{latency:?}");
        }
    }

    #[test]
    fn a_render_that_panics_ends_the_stream_and_its_drop_returns() {
        let mut render = Silence::new();
        render.panic_at = Some(3);
        let renders = Arc::clone(&render.renders);
        // A limit no other test gives, so that the drop's warning, were it
        // to give up on the thread, is this test's own.
        let timing = Timing {
            join_wait: Duration::from_millis(1_250),
            ..TIMING
        };
        let stream = start(AudioOutputConfig::default(), Box::new(render), timing)
            .unwrap_or_else(|error| panic!("{error}"));
        // The thread ends: its `Ending` disconnects the stream's `finished`.
        let ended = stream
            .finished
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv_timeout(Duration::from_secs(10));
        assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
        assert_eq!(
            renders.load(Ordering::Relaxed),
            4,
            "nothing renders after the panic"
        );
        assert_eq!(stream.latency(), None, "no device plays");
        drop(stream);
        // It joined the thread, which had ended, rather than give up on it.
        let lines = log::tail(log::RING_CAPACITY);
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("the audio thread did not stop within 1.25 s")),
            "{lines:?}"
        );
    }

    /// Silence, with a drop that waits until the test lets it go, or 10 s,
    /// should the test never come to it.
    struct HeldInDrop {
        release: mpsc::Receiver<()>,
        /// Where the drop says whether the test let it go.
        ended: mpsc::Sender<bool>,
    }

    impl AudioRender for HeldInDrop {
        fn render(&mut self, out: &mut [f32], _channels: u16, _sample_rate: u32) {
            out.fill(0.0);
        }

        fn underrun(&mut self) {}
    }

    impl Drop for HeldInDrop {
        fn drop(&mut self) {
            let released = self.release.recv_timeout(Duration::from_secs(10)).is_ok();
            // The test waits on the receiver.
            let _ = self.ended.send(released);
        }
    }

    #[test]
    fn the_drop_s_limit_covers_the_render_s_own_drop() {
        let timing = Timing {
            join_wait: Duration::from_millis(100),
            ..TIMING
        };
        let (release, held) = mpsc::channel();
        let (ended, render_dropped) = mpsc::channel();
        let render = HeldInDrop {
            release: held,
            ended,
        };
        let stream = start(AudioOutputConfig::default(), Box::new(render), timing)
            .unwrap_or_else(|error| panic!("{error}"));
        let dropped = Instant::now();
        drop(stream);
        let took = dropped.elapsed();

        // The drop waited its limit, then went on without the thread, which
        // is still in the render's drop: the test has not let it go.
        assert!(took >= timing.join_wait, "{took:?}");
        assert_eq!(render_dropped.try_recv(), Err(mpsc::TryRecvError::Empty));
        let lines = log::tail(log::RING_CAPACITY);
        assert!(
            lines.iter().any(|line| line.contains(
                "the audio thread did not stop within 0.1 s: it is left to end with the process"
            )),
            "{lines:?}"
        );
        release.send(()).expect("the render's drop waits for it");
        assert_eq!(
            render_dropped.recv_timeout(Duration::from_secs(10)),
            Ok(true),
            "the render's drop ended when the test let it go"
        );
    }

    /// Runs `body` on a thread of its own with COM started, as the audio
    /// thread has it.
    fn with_com(body: impl FnOnce() + Send) {
        thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _com = Com::start().unwrap_or_else(|fault| panic!("{fault}"));
                    body();
                })
                .join()
                .expect("the body does not panic");
        });
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn the_default_device_takes_every_channel_count_at_every_rate_s_ends() {
        with_com(|| {
            for channels in 1..=8 {
                for sample_rate in [8_000, 44_100, 48_000, 384_000] {
                    let config = AudioOutputConfig {
                        sample_rate,
                        channels,
                        latency_ms: 30,
                    };
                    let (mut device, format) = Endpoint::open(&config)
                        .unwrap_or_else(|failure| panic!("{config:?}: {}", failure.fault));
                    assert_eq!(
                        (format.sample_rate, format.channels),
                        (sample_rate, channels)
                    );
                    // A buffer of at least the latency asked for.
                    let frames = u64::try_from(format.buffer_frames).expect("a usize fits");
                    assert!(
                        frames * 1000 >= u64::from(sample_rate) * 30,
                        "{config:?}: {format:?}"
                    );
                    let room = device.room().unwrap_or_else(|fault| panic!("{fault}"));
                    assert_eq!(room, format.buffer_frames, "{config:?}: empty at first");
                    let silence = vec![0.0; room * usize::from(channels)];
                    device
                        .write(&silence)
                        .unwrap_or_else(|fault| panic!("{config:?}: {fault}"));
                    assert_eq!(device.room(), Ok(0), "{config:?}: full");
                }
            }
        });
    }

    /// Silence, with one period late by three buffers.
    struct Late {
        renders: Arc<AtomicUsize>,
        /// The render after which each underrun came.
        underruns: Arc<Mutex<Vec<usize>>>,
        late_by: Duration,
    }

    impl AudioRender for Late {
        fn render(&mut self, out: &mut [f32], _channels: u16, _sample_rate: u32) {
            out.fill(0.0);
            if self.renders.fetch_add(1, Ordering::Relaxed) == 20 {
                thread::sleep(self.late_by);
            }
        }

        fn underrun(&mut self) {
            let after = self.renders.load(Ordering::Relaxed);
            self.underruns
                .lock()
                .expect("no test panics while holding it")
                .push(after);
        }
    }

    #[test]
    #[ignore = "needs an audio device, to which it plays a second of silence"]
    fn the_default_device_reports_the_underrun_of_a_late_period_and_plays_on() {
        let renders = Arc::new(AtomicUsize::new(0));
        let underruns = Arc::new(Mutex::new(Vec::new()));
        let config = AudioOutputConfig::default();
        let render = Late {
            renders: Arc::clone(&renders),
            underruns: Arc::clone(&underruns),
            // Three buffers of 30 ms, and some.
            late_by: Duration::from_millis(3 * 30 + 50),
        };
        let stream =
            open_audio(&config, Box::new(render)).unwrap_or_else(|error| panic!("{error}"));
        let latency = stream.latency().expect("the default device opened");
        assert!(latency <= Duration::from_millis(100), "{latency:?}");

        let deadline = Instant::now() + Duration::from_secs(10);
        while renders.load(Ordering::Relaxed) < 60 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        // The device was not lost on the way, which would have left the
        // stream without a latency for a second.
        let after = stream.latency();
        drop(stream);
        assert!(renders.load(Ordering::Relaxed) >= 60, "it stopped playing");
        assert_eq!(after, Some(latency));
        let underruns = underruns
            .lock()
            .expect("no test panics while holding it")
            .clone();
        // The late period was the 21st render: the wake after it finds the
        // buffer empty, before the 22nd.
        assert!(
            underruns.contains(&21),
            "underruns after renders {underruns:?}"
        );
    }
}
