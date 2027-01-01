//! A small mixer that is no Live (#379), for the tests: of the hub's task that
//! follows one, of the whole hub, and of the page in a browser (the program of
//! this crate). The shared crate serves it, as it serves smixer. It is in no
//! bundle.

mod page;

use std::net::{SocketAddr, TcpListener};
use std::time::Duration;

use axum::Router;
use axum::serve::ListenerExt;
use tokio::runtime::Runtime;
use wstack_mixer::{Can, Kind, Level, Loudness, Muting, Range, Strip, Value};

pub use wstack_mixer::serve;
use wstack_mixer::serve::{Desk, Job, Keys};

/// How often it gives its loudness.
const LOUDNESS: Duration = Duration::from_millis(50);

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
        },
        loudness: vec!["before".into()],
        ..Strip::default()
    }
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
        desk.list("evening", strips).expect("a good list");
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
        runs.spawn(async move {
            while let Some(job) = jobs.recv().await {
                if let Job::Step(step) = job {
                    step.done();
                }
            }
        });
        let (served, key) = (desk.clone(), key.to_string());
        let beside = page::router(desk.clone());
        runs.spawn(async move { attend(served, &key, beside, listener).await });
        Self {
            desk,
            address,
            runs,
        }
    }

    /// Ends it, and with it every connection.
    pub fn stop(self) {
        self.runs.shutdown_background();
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
