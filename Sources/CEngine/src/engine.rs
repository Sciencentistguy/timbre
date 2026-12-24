//! Decides when to filter audio. One thread owns the session and everything that can block.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use objc2_core_audio::{
    AudioObjectID, kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioDevicePropertyNominalSampleRate,
    kAudioDevicePropertyStreamConfiguration, kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices,
};
use serde::Serialize;

use crate::hal::{self, Listener, Notify, SYSTEM};
use crate::meter::Meter;
use crate::permission::{self, Permission};
use crate::processor::{Processor, Programs};
use crate::program::Program;
use crate::session::{Session, Target};
use crate::settings::Settings;

/// How often to check for stalled audio while running, and for missed notifications otherwise.
const TICK: Duration = Duration::from_secs(2);
/// The same while flat, when only a missed notification could matter. Timbre may spend most of its time like this.
const FLAT_TICK: Duration = Duration::from_secs(60);
/// Devices announce several changes in quick succession, and may not be ready until the last.
const SETTLE: Duration = Duration::from_millis(150);
/// An open session keeps the device and the Mac awake, so close it when nothing plays. Also applies once the settings are
/// flat, as they may only be so for a moment while a band is being dragged.
const IDLE: Duration = Duration::from_secs(15);
const STALL: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Off,
    AwaitingPermission,
    PermissionDenied,
    NoDevice,
    /// Nothing is playing.
    Idle,
    /// The settings would not change anything, so audio is left alone.
    Flat,
    Running,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: State,
    pub error: Option<String>,
    pub device_name: Option<String>,
    #[serde(rename = "deviceUID")]
    pub device_uid: Option<String>,
    pub sample_rate: f64,
}

pub enum Command {
    /// Applies the settings to one device only.
    Configure {
        device_uid: String,
        settings: Settings,
    },
    SetEnabled(bool),
    /// Something about the system may have changed.
    Check,
    Quit,
}

pub struct Engine {
    commands: Sender<Command>,
    finished: Receiver<()>,
    pub meter: Arc<Meter>,
    status: Arc<Mutex<Status>>,
}

impl Engine {
    /// Follows the default output device unless given another one's UID. Calls `on_change` on another thread.
    pub fn new(device_uid: Option<String>, on_change: impl Fn() + Send + 'static) -> Self {
        let (commands, receiver) = channel();
        let (finish, finished) = channel();
        let meter = Arc::new(Meter::new());
        let status = Arc::new(Mutex::new(Status::default()));
        let controller = Controller {
            device_uid,
            enabled: false,
            configuration: None,
            meter: meter.clone(),
            status: status.clone(),
            on_change: Box::new(on_change),
            commands: commands.clone(),
            has_requested_permission: false,
            device: None,
            session: None,
            retry: None,
        };
        std::thread::Builder::new()
            .name("engine".into())
            .spawn(move || {
                controller.run(&receiver);
                // Nobody is listening once `drop` has given up waiting.
                let _ = finish.send(());
            })
            .expect("the system can start a thread");
        Self { commands, finished, meter, status }
    }

    pub fn send(&self, command: Command) {
        // The thread only stops in `drop`.
        let _ = self.commands.send(command);
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Command::Quit);
        // Core Audio cleans up after the process if it is too busy to do so now.
        let _ = self.finished.recv_timeout(Duration::from_secs(1));
    }
}

struct Active {
    session: Session,
    programs: Programs,
    cycles: u64,
    last_cycle: Instant,
    last_use: Instant,
}

struct Watched {
    id: AudioObjectID,
    _listeners: Vec<Listener>,
}

struct Retry {
    at: Instant,
    delay: Duration,
    error: String,
}

struct Controller {
    device_uid: Option<String>,
    enabled: bool,
    /// The settings, and the UID of the device that they are for.
    configuration: Option<(String, Settings)>,
    meter: Arc<Meter>,
    status: Arc<Mutex<Status>>,
    on_change: Box<dyn Fn() + Send>,
    commands: Sender<Command>,
    has_requested_permission: bool,
    device: Option<Watched>,
    session: Option<Active>,
    retry: Option<Retry>,
}

impl Controller {
    fn run(mut self, receiver: &Receiver<Command>) {
        let commands = self.commands.clone();
        // Leaked, as notifications can still arrive once their listener is gone.
        let notify: Notify = Box::new(move || {
            let _ = commands.send(Command::Check);
        });
        let notify: &'static Notify = Box::leak(Box::new(notify));
        let _listeners = [kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices]
            .map(|selector| Listener::new(SYSTEM, selector, notify));

        let mut tick = TICK;
        loop {
            let mut next = if self.enabled {
                receiver.recv_timeout(tick)
            } else {
                receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            // Apply everything that is waiting, as dragging a slider sends many settings.
            loop {
                match next {
                    Ok(Command::Configure { device_uid, settings }) => self.configure(device_uid, settings),
                    Ok(Command::SetEnabled(enabled)) => {
                        self.enabled = enabled;
                        self.retry = None;
                    }
                    Ok(Command::Check) => {}
                    Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => break,
                }
                next = receiver.try_recv().map_err(|_| RecvTimeoutError::Timeout);
            }
            let status = self.update(notify);
            tick = if status.state == State::Flat { FLAT_TICK } else { TICK };
            self.publish(status);
        }
    }

    fn configure(&mut self, device_uid: String, settings: Settings) {
        if let Some(active) = self.session.as_mut().filter(|active| active.session.target.uid == device_uid) {
            let target = &active.session.target;
            active.programs.write(Program::new(&settings, target.sample_rate, target.channels));
        }
        self.configuration = Some((device_uid, settings));
    }

    fn publish(&self, status: Status) {
        let mut current = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if *current != status {
            *current = status;
            drop(current);
            (self.on_change)();
        }
    }

    fn update(&mut self, notify: &'static Notify) -> Status {
        self.watch_device(notify);
        let device = self.device.as_ref().map(|device| device.id);
        let mut target = device.and_then(|device| Target::new(device).ok());
        let mut status = Status {
            device_name: device.and_then(|device| hal::name(device).ok()),
            device_uid: target.as_ref().map(|target| target.uid.clone()),
            sample_rate: target.as_ref().map_or(0.0, |target| target.sample_rate),
            ..Status::default()
        };

        if !self.enabled {
            self.session = None;
            return status;
        }
        if let Some(state) = self.missing_permission() {
            self.session = None;
            return Status { state, ..status };
        }

        if self.session.as_ref().is_some_and(|active| Some(&active.session.target) != target.as_ref()) {
            self.session = None;
            std::thread::sleep(SETTLE);
            target = device.and_then(|device| Target::new(device).ok());
        }
        let Some(target) = target else { return Status { state: State::NoDevice, ..status } };

        // A new device must not play with the last one's settings. The app sends its own once it sees the new status.
        let settings = self.configuration.as_ref().filter(|(uid, _)| *uid == target.uid).map(|(_, settings)| settings);
        let is_flat =
            settings.is_some_and(|settings| !Program::is_needed(settings, target.sample_rate, target.channels));
        let is_used = !is_flat && hal::is_used_by_others(target.device);
        if let Some(active) = &mut self.session {
            active.observe(is_used);
            if active.last_use.elapsed() > IDLE || active.last_cycle.elapsed() > STALL {
                self.session = None;
            }
        }
        if !is_used {
            // Nothing is being tried again, so there is no failure to report.
            self.retry = None;
        }
        let may_retry = self.retry.as_ref().is_none_or(|retry| Instant::now() >= retry.at);
        if let Some(settings) = settings.filter(|_| self.session.is_none() && is_used && may_retry) {
            let program = Program::new(settings, target.sample_rate, target.channels);
            self.start(target, program);
        }

        status.state = if self.session.is_some() {
            State::Running
        } else if let Some(retry) = &self.retry {
            status.error = Some(retry.error.clone());
            State::Failed
        } else if is_flat {
            State::Flat
        } else {
            State::Idle
        };
        status
    }

    fn start(&mut self, target: Target, program: Program) {
        let (programs, processor) = Processor::new(program, target.sample_rate, target.channels);
        match Session::start(target, processor, self.meter.clone()) {
            Ok(session) => {
                let now = Instant::now();
                self.session = Some(Active { session, programs, cycles: 0, last_cycle: now, last_use: now });
                self.retry = None;
            }
            Err(error) => {
                let delay = self.retry.as_ref().map_or(TICK, |retry| (retry.delay * 2).min(LONGEST_RETRY));
                self.retry = Some(Retry { at: Instant::now() + delay, delay, error: error.to_string() });
            }
        }
    }

    fn missing_permission(&mut self) -> Option<State> {
        match permission::status() {
            Permission::Granted => None,
            Permission::Denied => Some(State::PermissionDenied),
            Permission::NotDetermined => {
                if !self.has_requested_permission {
                    self.has_requested_permission = true;
                    let commands = self.commands.clone();
                    permission::request(move || {
                        let _ = commands.send(Command::Check);
                    });
                }
                Some(State::AwaitingPermission)
            }
        }
    }

    fn watch_device(&mut self, notify: &'static Notify) {
        let id = match &self.device_uid {
            Some(uid) => hal::device_with_uid(uid),
            None => hal::default_output(),
        };
        if self.device.as_ref().map(|device| device.id) == id {
            return;
        }
        self.retry = None;
        self.device = id.map(|id| Watched {
            id,
            _listeners: [
                kAudioDevicePropertyDeviceIsRunningSomewhere,
                kAudioDevicePropertyNominalSampleRate,
                kAudioDevicePropertyStreamConfiguration,
            ]
            .map(|selector| Listener::new(id, selector, notify))
            .into(),
        });
    }
}

impl Active {
    fn observe(&mut self, is_used: bool) {
        let now = Instant::now();
        let cycles = self.session.cycles();
        if cycles != self.cycles {
            self.cycles = cycles;
            self.last_cycle = now;
        }
        if is_used {
            self.last_use = now;
        }
    }
}
