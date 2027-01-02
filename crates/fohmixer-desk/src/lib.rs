//! A small mixer that is no Live (#379), for the tests: of the hub's task that
//! follows one, of the whole hub, and of the page in a browser (the program of
//! this crate). The shared crate serves it, as it serves smixer. It is in no
//! bundle.

mod page;
mod played;

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::serve::ListenerExt;
use tokio::runtime::Runtime;
use wstack_mixer::{
    Can, Device, DeviceNow, DeviceState, Kind, Level, Loudness, Muting, Place, Range, Setting,
    Strip, Takes, Value,
};

pub use played::Played;
pub use wstack_mixer::serve;
use wstack_mixer::serve::{Block, Desk, Job, Keys};

/// How often it gives its loudness.
const LOUDNESS: Duration = Duration::from_millis(50);
/// Where a strip that [`sings`] can be heard: as it comes in, and before its
/// fader.
const PLACES: [&str; 2] = ["in", "before"];
/// Its sound: samples a second, and those of a piece of 10 ms.
const RATE: u32 = 48_000;
const PIECE: u32 = RATE / 100;
/// A tone of 1 kHz at −12 dBFS.
const TONE: (f64, f64) = (1000.0, 0.25);

/// A strip with a fader, a mute and a pan, whose loudness is that before its fader.
#[must_use]
pub fn strip(id: &str, name: &str) -> Strip {
    Strip {
        id: id.into(),
        name: name.into(),
        channels: 2,
        can: Can {
            fader: Some(Range::new(-60.0, 6.0)),
            mute: Some(Muting {}),
            trim: None,
            pan: Some(Range::new(-1.0, 1.0)),
            ..Can::default()
        },
        loudness: vec!["before".into()],
        ..Strip::default()
    }
}

/// The same, which can be heard: [`Mixer::sing`] gives its sound.
#[must_use]
pub fn sings(strip: Strip) -> Strip {
    let place = |id: &str| Place {
        id: id.into(),
        ..Place::default()
    };
    Strip {
        sound: PLACES.map(place).into(),
        ..strip
    }
}

/// The same, which a surface plays into at this rate: [`Mixer::played`] has
/// what came.
#[must_use]
pub fn plays(strip: Strip, rate: u32) -> Strip {
    let takes = Takes {
        rates: vec![rate],
        channels: 2,
    };
    Strip {
        can: Can {
            play: Some(takes),
            ..strip.can
        },
        ..strip
    }
}

/// The same with these devices, one behind the other, all on. Their ids are
/// their places: `d1`, `d2`.
#[must_use]
pub fn carries(strip: Strip, names: &[&str]) -> Strip {
    let device = |(at, name): (usize, &&str)| Device {
        id: format!("d{}", at + 1),
        name: (*name).into(),
        ..Device::default()
    };
    Strip {
        devices: names.iter().enumerate().map(device).collect(),
        ..strip
    }
}

/// The same with dfb's module as a part of the mixer and not a plug-in
/// (#393): its list has the value that says how much it takes away. What it
/// does stands in the strip's state.
#[must_use]
pub fn with_own_dfb(mut strip: Strip) -> Strip {
    let takes = Setting {
        id: "takes_db".into(),
        name: "Takes".into(),
        unit: "dB".into(),
        min: None,
        max: None,
        writable: false,
    };
    for dfb in strip.devices.iter_mut().filter(|d| d.name == "dfb") {
        dfb.values = vec![takes.clone()];
    }
    strip
}

/// What goes out: no fader, only its loudness.
#[must_use]
pub fn output(id: &str, name: &str) -> Strip {
    Strip {
        kind: Kind::Output,
        can: Can::default(),
        ..strip(id, name)
    }
}

/// Lets in who has the key, on this port, until the task ends. `beside` is
/// what else is there.
///
/// # Panics
///
/// Where the system gives no socket.
pub async fn attend(desk: Desk, key: &str, beside: Router, listener: TcpListener) {
    let keys = Keys::new(key.into(), None).expect("a good key");
    let router = desk.router(keys, &["example.org"], beside);
    listener.set_nonblocking(true).expect("a socket");
    let listener = tokio::net::TcpListener::from_std(listener).expect("a socket");
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
        .await
        .expect("it serves until its task ends");
}

/// A mixer that does all that it is asked for, in a runtime of its own: with
/// it its connections end too, as with a program that ends.
pub struct Mixer {
    pub desk: Desk,
    pub address: SocketAddr,
    runs: Runtime,
    /// The sounds somebody wants, and the number for their blocks.
    wanted: Arc<Mutex<Sounds>>,
    played: Arc<Mutex<Vec<Played>>>,
    /// Whether it says that it is on.
    on: Arc<AtomicBool>,
}

/// A strip and a place in it, and the number of the wish.
type Sounds = BTreeMap<(String, String), u64>;

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Mixer {
    /// At `at`, with these strips, each with a fader at its level, open and in
    /// the middle.
    ///
    /// # Panics
    ///
    /// Where the port is taken.
    #[must_use]
    pub fn start(at: &str, key: &str, strips: Vec<Strip>, levels: &[(&str, f64)]) -> Self {
        let (desk, mut jobs) = Desk::new("Test mixer", "1.2.3");
        let on = |device: &Device| {
            let now = DeviceNow {
                on: Value::is(true),
                state: DeviceState::Runs,
                ..DeviceNow::default()
            };
            (device.id.clone(), now)
        };
        let devices: Vec<(String, BTreeMap<String, DeviceNow>)> = strips
            .iter()
            .map(|strip| (strip.id.clone(), strip.devices.iter().map(on).collect()))
            .collect();
        desk.list("evening", strips).expect("a good list");
        for (id, devices) in devices {
            desk.now(&id, |now| now.devices = devices);
        }
        for (id, db) in levels {
            desk.now(id, |now| {
                now.fader = Some(Value::is(Level::Db(*db)));
                now.mute = Some(Value::is(false));
                now.pan = Some(Value::is(0.0));
            });
        }
        desk.ready(Ok(()));
        let listener = TcpListener::bind(at).expect("a free port");
        let address = listener.local_addr().expect("its address");
        let runs = Runtime::new().expect("a runtime");
        let (wanted, played) = (Arc::default(), Arc::default());
        let (wants, to) = (Arc::clone(&wanted), Arc::clone(&played));
        runs.spawn(async move {
            while let Some(job) = jobs.recv().await {
                match job {
                    Job::Step(step) => step.done(),
                    Job::Play(step) => drop(tokio::spawn(played::hear(step, Arc::clone(&to)))),
                    Job::Wanted(taps) => *lock(&wants) = taps.sound,
                    Job::List(_) | Job::Ramp(_) => {}
                }
            }
        });
        let (served, key) = (desk.clone(), key.to_string());
        let on = Arc::new(AtomicBool::new(true));
        let beside = page::router(desk.clone(), Arc::clone(&on));
        runs.spawn(async move { attend(served, &key, beside, listener).await });
        Self {
            desk,
            address,
            runs,
            wanted,
            played,
            on,
        }
    }

    /// Says that it is on, or off, from now on; its strips stay there and
    /// take what they are told. That it plays no more is [`Desk::ready`]'s.
    pub fn turn(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// What surfaces have played so far, the newest last.
    #[must_use]
    pub fn played(&self) -> Vec<Played> {
        lock(&self.played).clone()
    }

    /// Ends it, and with it every connection. Its port is free then: a mixer
    /// that comes back is started there at once.
    ///
    /// # Panics
    ///
    /// Where a task of it did.
    pub fn stop(self) {
        // Of a thread of its own: a test that waits here is a task itself.
        let ends = move || self.runs.shutdown_timeout(Duration::from_secs(5));
        std::thread::spawn(ends).join().expect("its end");
    }

    /// Gives a tone at each strip that [`sings`], from now on, to whoever asks.
    pub fn sing(&self) {
        let (desk, wanted) = (self.desk.clone(), Arc::clone(&self.wanted));
        self.runs.spawn(async move {
            let began = SystemTime::now();
            let mut every = tokio::time::interval(Duration::from_millis(10));
            for first in (0..).step_by(PIECE as usize) {
                every.tick().await;
                let tone = |n: u64| {
                    let at = n as f64 / f64::from(RATE);
                    (TONE.1 * (std::f64::consts::TAU * TONE.0 * at).sin()) as f32
                };
                let piece = first..first + u64::from(PIECE);
                let samples: Vec<f32> = piece.flat_map(|n| [tone(n); 2]).collect();
                let wanted = lock(&wanted).clone();
                for ((strip, place), wish) in wanted {
                    let block = Block {
                        wish,
                        first,
                        at: began + Duration::from_millis(first / u64::from(RATE / 1000)),
                        rate: RATE,
                        channels: 2,
                        samples: &samples,
                    };
                    desk.sound(&strip, &place, &block);
                }
            }
        });
    }

    /// Gives these loudnesses, one a strip, until `done`.
    pub async fn loud_until<T>(&self, each: &[f32], done: impl Future<Output = T>) -> T {
        let places: Vec<Loudness> = each
            .iter()
            .map(|&short| Loudness {
                short,
                voice: short,
            })
            .collect();
        let mut done = std::pin::pin!(done);
        loop {
            let list = self.desk.state().mixer.set_up.version;
            self.desk.loudness(list, &places);
            tokio::select! {
                done = &mut done => return done,
                () = tokio::time::sleep(LOUDNESS) => {}
            }
        }
    }
}
