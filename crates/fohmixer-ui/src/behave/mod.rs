//! The surface's behaviour as pure state machines (no DOM, no clock): the
//! components feed them pointer events and the time, and apply what they
//! return. Everything here is unit-tested natively; the parity numbers come
//! from the TouchOSC scripts of `abl-touchosc` (fader_script 2.5.4,
//! mute_button 2.7.2, pan_control 1.5.3, meter_script 2.5.2,
//! document_script 2.10.0), as the S4 design note quotes them, the Stream
//! Deck's presses (#52, `deck`), the hold that opens a channel's detail
//! (#71, `hold`), the Pro-Q 4 screen's finger and picture (#71 PR E,
//! `eq`), the backing-tracks fader's drag and look (#58, `vca`), the
//! page's idle state (#51, `idle`), AbleSet's tab (#90, `ableset`),
//! iemmixer's tab and its frame's life (#166, `iem`), the
//! rail buttons with an automatic mode (#104, #130, D18, `rail`), the
//! fader link's marks and same-dB move (#130, `fader_link`), REVERB's
//! button and the faders' marks (#130, `reverb`), AUTOTUNE's button
//! (#104, D19, `autotune`), the strip's marks line (#151, `marks`) and
//! its loudness reading (#151, `lufs`), the sectors page's reorder
//! mode, ARRANGE (#148, `arrange_drag`), and the recording watch's looks
//! (#172, `rec`), a fader's LUFS history in its detail (#219,
//! `lufs_history`), the Claps strip's column (#220, `claps`), the
//! input trims' verdict, suggestion and warning (#319, `trim`), and the
//! review's page (#320, `review`).

pub mod ableset;
pub mod arrange_drag;
pub mod arrange_edit;
pub mod autotune;
pub mod claps;
pub mod colour;
pub mod column;
pub mod db_text;
pub mod deck;
pub mod dfb;
pub mod eq;
pub mod eq_view;
pub mod fader;
pub mod fader_link;
pub mod gone;
pub mod hall;
pub mod hold;
pub mod idle;
pub mod iem;
pub mod label;
pub mod letters;
pub mod link;
pub mod listen;
pub mod live_down;
pub mod lock;
pub mod login;
pub mod lufs;
pub mod lufs_history;
pub mod marks;
pub mod meter;
pub mod mute;
pub mod mute_alarm;
pub mod mute_guard;
pub mod pan;
pub mod peak;
pub mod presenter;
pub mod rail;
pub mod rec;
pub mod reverb;
pub mod review;
pub mod scale;
pub mod scenes;
pub mod sheet;
pub mod solo;
pub mod status;
pub mod timing;
pub mod toggle;
pub mod trim;
pub mod vca;
pub mod voice;

/// A colour as 0–255 channels (fractional while it fades).
pub type Rgb = [f64; 3];
