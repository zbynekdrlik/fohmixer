//! `fohmixer-desk <port>`: the small mixer for the browser tests, on this
//! computer alone. The first line of its input is the key it lets in; it ends
//! with its input, so that a dead harness leaves none behind.

use std::io::BufRead;

use fohmixer_desk::{Mixer, carries, output, sings, strip};

/// Its strips: the first two stand on the pages of the tests. The first can
/// be heard and has a Pro-Q 4; the second has no sound to give and no pan, as a group of strips
/// has none, and dfb's module with a Gate behind it.
const LEVELS: [(&str, f64); 2] = [("strip:hand-1", -10.0), ("strip:hand-2", -20.0)];
/// The loudness before the fader of each, and that of the sound as sent.
const LOUDNESS: [f32; 3] = [-20.0, -30.0, -14.3];

fn main() {
    let port = std::env::args()
        .nth(1)
        .expect("usage: fohmixer-desk <port>   (the key is read from stdin)");
    let mut key = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut key)
        .expect("the key");
    let mut group = strip("strip:hand-2", "Hand 2");
    group.can.pan = None;
    let strips = vec![
        carries(sings(strip("strip:hand-1", "Hand 1")), &["Gain", "Pro-Q 4"]),
        carries(group, &["dfb", "Gate", "Compressor"]),
        output("stream", "Stream"),
    ];
    let mixer = Mixer::start(&format!("127.0.0.1:{port}"), key.trim(), strips, &LEVELS);
    mixer.sing();
    println!("fohmixer-desk listens on {}", mixer.address);
    let (ended, end) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ = ended.send(());
    });
    let runs = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let _ = runs.block_on(mixer.loud_until(&LOUDNESS, end));
}
