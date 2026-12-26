//! A recording's sound file (#320): the hub's Opus packets as they are in an
//! Ogg stream (RFC 7845), a page a second, so a player and a browser open
//! and seek it, and one cut off by a crash plays to its last whole page.
//! The pages come from the `ogg` crate; the two header packets are here.

use std::io::{self, Write};

use fohmixer_proto::listen::{CHANNELS, FRAME, SAMPLE_RATE};
use ogg::{PacketWriteEndInfo, PacketWriter};

use super::place::FRAME_MS;

/// The packets of a page: a second.
pub const PAGE_PACKETS: u64 = 1000 / FRAME_MS;
/// How many samples the hub's encoder is behind its input: a player leaves
/// them out at the start. 2.5 ms: it does not look ahead for speech.
pub const PRE_SKIP: u16 = 120;
/// 20 ms of silence, stereo: CELT fullband, its silence flag set.
pub const SILENCE: [u8; 3] = [0xFC, 0xFF, 0xFE];

/// The `OpusHead` packet; `pre_skip` as [`PRE_SKIP`].
pub fn opus_head(pre_skip: u16) -> Vec<u8> {
    let mut head = b"OpusHead\x01".to_vec();
    head.push(CHANNELS as u8);
    head.extend(pre_skip.to_le_bytes());
    head.extend(SAMPLE_RATE.to_le_bytes());
    // No gain, mapping family 0 (stereo).
    head.extend([0, 0, 0]);
    head
}

/// The `OpusTags` packet: the hub's version and the song's title.
pub fn opus_tags(vendor: &str, title: &str) -> Vec<u8> {
    // A text with its length before it (a song's name is short).
    let text = |text: &str| {
        let len = u32::try_from(text.len()).unwrap_or(0);
        [&len.to_le_bytes(), text.as_bytes()].concat()
    };
    [
        b"OpusTags".to_vec(),
        text(vendor),
        1u32.to_le_bytes().to_vec(),
        text(&format!("TITLE={title}")),
    ]
    .concat()
}

/// The granule position after `packets`: 48 kHz samples, the pre-skip among
/// them (the decoder plays it and leaves it out).
fn granule(packets: u64) -> u64 {
    packets * FRAME as u64
}

/// How long a file up to `granule` plays, ms.
pub fn len_ms(granule: u64, pre_skip: u16) -> u64 {
    granule.saturating_sub(u64::from(pre_skip)) * 1000 / u64::from(SAMPLE_RATE)
}

/// The sound file while it is written.
pub struct OpusFile<W: Write> {
    ogg: PacketWriter<'static, W>,
    serial: u32,
    /// The packets taken, the held one among them.
    written: u64,
    /// The newest packet: written once the next one comes, or as the
    /// stream's last.
    held: Option<Vec<u8>>,
}

impl<W: Write> OpusFile<W> {
    /// Begins the file on `out` with its two header pages.
    pub fn new(out: W, serial: u32, pre_skip: u16, vendor: &str, title: &str) -> io::Result<Self> {
        let mut file = Self {
            ogg: PacketWriter::new(out),
            serial,
            written: 0,
            held: None,
        };
        file.put(opus_head(pre_skip), PacketWriteEndInfo::EndPage, 0)?;
        file.put(opus_tags(vendor, title), PacketWriteEndInfo::EndPage, 0)?;
        Ok(file)
    }

    /// The packets taken so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    fn put(&mut self, packet: Vec<u8>, end: PacketWriteEndInfo, granule: u64) -> io::Result<()> {
        self.ogg.write_packet(packet, self.serial, end, granule)?;
        if end == PacketWriteEndInfo::NormalPacket {
            return Ok(());
        }
        // A page is whole: it goes to the file now.
        self.ogg.inner_mut().flush()
    }

    /// One packet more.
    pub fn push(&mut self, packet: Vec<u8>) -> io::Result<()> {
        let before = self.written;
        self.written += 1;
        let Some(held) = self.held.replace(packet) else {
            return Ok(());
        };
        let end = if before.is_multiple_of(PAGE_PACKETS) {
            PacketWriteEndInfo::EndPage
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        self.put(held, end, granule(before))
    }

    /// Ends the stream (one silent packet when it is empty).
    pub fn finish(mut self) -> io::Result<W> {
        if self.held.is_none() {
            self.push(SILENCE.to_vec())?;
        }
        if let Some(held) = self.held.take() {
            self.put(held, PacketWriteEndInfo::EndStream, granule(self.written))?;
        }
        Ok(self.ogg.into_inner())
    }
}

/// The granule position of the last whole page in the end of a file (one
/// cut off by a crash).
pub fn last_granule(tail: &[u8]) -> Option<u64> {
    (0..tail.len()).rev().find_map(|at| whole_page(&tail[at..]))
}

/// The granule position of the page `bytes` begin with, when it is whole
/// and a packet ends on it.
fn whole_page(bytes: &[u8]) -> Option<u64> {
    if !bytes.starts_with(b"OggS") {
        return None;
    }
    let segments = usize::from(*bytes.get(26)?);
    let lacing = bytes.get(27..27 + segments)?;
    let body: usize = lacing.iter().map(|n| usize::from(*n)).sum();
    bytes.get(27 + segments..27 + segments + body)?;
    let granule = u64::from_le_bytes(bytes.get(6..14)?.try_into().ok()?);
    (granule != u64::MAX).then_some(granule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::PacketReader;
    use opus::{Channels, Decoder};
    use std::io::Cursor;

    fn file(packets: u64) -> Vec<u8> {
        let mut file = OpusFile::new(Vec::new(), 7, 120, "fohmixer 1", "012 Song").unwrap();
        for n in 0..packets {
            file.push(vec![0xFC, n as u8]).unwrap();
        }
        assert_eq!(file.written(), packets);
        file.finish().unwrap()
    }

    /// Every page: its granule position and its flags.
    fn pages(bytes: &[u8]) -> Vec<(u64, u8)> {
        (0..bytes.len())
            .filter_map(|at| whole_page(&bytes[at..]).map(|g| (g, bytes[at + 5])))
            .collect()
    }

    #[test]
    fn a_file_has_its_two_heads_then_a_page_a_second_and_its_last_page_ends_it() {
        let bytes = file(120);
        assert_eq!(
            pages(&bytes),
            vec![
                (0, 2),
                (0, 0),
                (50 * 960, 0),
                (100 * 960, 0),
                (120 * 960, 4)
            ]
        );
        let mut reader = PacketReader::new(Cursor::new(&bytes));
        let head = reader.read_packet().unwrap().unwrap();
        assert_eq!(head.data, opus_head(120));
        assert_eq!(
            reader.read_packet().unwrap().unwrap().data,
            opus_tags("fohmixer 1", "012 Song")
        );
        let sound: Vec<u8> = std::iter::from_fn(|| reader.read_packet().unwrap())
            .map(|p| p.data[1])
            .collect();
        assert_eq!(
            sound,
            (0..120).collect::<Vec<u8>>(),
            "each packet, in order"
        );
        assert_eq!(PAGE_PACKETS, 50);
    }

    #[test]
    fn the_last_second_page_is_the_last_when_the_length_is_whole() {
        assert_eq!(
            pages(&file(100))[2..],
            [(50 * 960, 0), (100 * 960, 4)],
            "no empty page after it"
        );
    }

    #[test]
    fn the_heads_are_rfc_7845s() {
        assert_eq!(
            opus_head(312),
            [
                b"OpusHead".as_slice(),
                &[1, 2, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]
            ]
            .concat()
        );
        assert_eq!(
            opus_tags("ab", "Song"),
            [
                b"OpusTags".as_slice(),
                &[2, 0, 0, 0],
                b"ab",
                &[1, 0, 0, 0],
                &[10, 0, 0, 0],
                b"TITLE=Song"
            ]
            .concat()
        );
    }

    #[test]
    fn a_page_goes_to_the_file_as_soon_as_it_is_whole() {
        let mut file = OpusFile::new(Vec::new(), 7, 120, "v", "t").unwrap();
        for n in 0..50 {
            file.push(vec![0xFC, n]).unwrap();
        }
        let before = file.ogg.inner().len();
        file.push(vec![0xFC, 50]).unwrap();
        assert!(file.ogg.inner().len() > before, "the 50th closed its page");
        assert_eq!(last_granule(file.ogg.inner()), Some(50 * 960));
    }

    /// Counts the times it is told to write out what it holds.
    #[derive(Default)]
    struct Out(usize);

    impl Write for Out {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0 += 1;
            Ok(())
        }
    }

    #[test]
    fn the_disk_gets_whole_pages_only() {
        let mut file = OpusFile::new(Out::default(), 7, 120, "v", "t").unwrap();
        assert_eq!(file.ogg.inner().0, 2, "its two heads");
        for n in 0..50 {
            file.push(vec![0xFC, n]).unwrap();
        }
        assert_eq!(file.ogg.inner().0, 2);
        file.push(vec![0xFC, 50]).unwrap();
        assert_eq!(file.ogg.inner().0, 3, "a second");
        assert_eq!(file.finish().unwrap().0, 4);
    }

    #[test]
    fn a_file_without_a_packet_is_one_silent_packet_long() {
        let bytes = file(0);
        assert_eq!(pages(&bytes), vec![(0, 2), (0, 0), (960, 4)]);
    }

    #[test]
    fn a_silent_packet_decodes_to_20_ms_of_nothing() {
        let mut decoder = Decoder::new(SAMPLE_RATE, Channels::Stereo).unwrap();
        let mut pcm = vec![1.0f32; FRAME * CHANNELS];
        assert_eq!(
            decoder.decode_float(&SILENCE, &mut pcm, false).unwrap(),
            FRAME
        );
        assert!(pcm.iter().all(|s| s.abs() < 1e-6), "{:?}", &pcm[..4]);
    }

    #[test]
    fn a_decoded_tone_comes_as_late_as_a_player_leaves_out() {
        // No shift of this up to 20 ms looks like another one.
        let tone = |n: usize| {
            let at = |hertz: f32| (std::f32::consts::TAU * hertz * n as f32 / 48_000.0).sin();
            0.3 * at(50.0) + 0.2 * at(370.0) + 0.1 * at(1_130.0)
        };
        let mut encoder = wstack_listen::encode::Encoder::new().unwrap();
        let mut decoder = Decoder::new(SAMPLE_RATE, Channels::Stereo).unwrap();
        let mut heard = Vec::new();
        for frame in 0..50 {
            let samples: Vec<f32> = (0..FRAME * CHANNELS)
                .map(|n| tone(frame * FRAME + n / CHANNELS))
                .collect();
            let packet = encoder.encode(&samples).unwrap();
            let mut pcm = vec![0.0; FRAME * CHANNELS];
            decoder.decode_float(&packet, &mut pcm, false).unwrap();
            heard.extend(pcm.into_iter().step_by(CHANNELS));
        }
        // How far it is off when it is so many samples late; the start left out.
        let off = |late: usize| -> f32 {
            let some = (heard.len() / 2..).take(4_800);
            some.map(|n| (heard[n] - tone(n - late)).powi(2)).sum()
        };
        let late = (0..FRAME).min_by(|a, b| off(*a).total_cmp(&off(*b)));
        assert_eq!(late, Some(usize::from(PRE_SKIP)));
    }

    #[test]
    fn a_recording_has_128_kbit_a_second() {
        // Noise, as busy as music gets, 10 s long.
        let mut last = 1_u32;
        let mut noise = || {
            last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            0.5 * (f64::from(last) / f64::from(u32::MAX) - 0.5) as f32
        };
        let mut encoder = wstack_listen::encode::Encoder::new().unwrap();
        let bytes: usize = (0..500)
            .map(|_| {
                let samples: Vec<f32> = (0..FRAME * CHANNELS).map(|_| noise()).collect();
                encoder.encode(&samples).unwrap().len()
            })
            .sum();
        let kbit = bytes * 8 / 10 / 1000;
        assert!((126..=130).contains(&kbit), "{kbit}");
    }

    #[test]
    fn the_last_whole_page_tells_how_long_a_cut_off_file_plays() {
        let bytes = file(120);
        assert_eq!(last_granule(&bytes), Some(120 * 960));
        // Its last page torn: the page before it counts.
        assert_eq!(last_granule(&bytes[..bytes.len() - 1]), Some(100 * 960));
        assert_eq!(last_granule(&bytes[..40]), None, "no head whole");
        assert_eq!(last_granule(b""), None);
        assert_eq!(len_ms(100 * 960, 120), 1997);
        assert_eq!(len_ms(0, 120), 0);
    }

    #[test]
    fn a_page_no_packet_ends_on_says_nothing() {
        let mut page = b"OggS\0\0".to_vec();
        page.extend(u64::MAX.to_le_bytes());
        page.extend([0; 12]);
        page.push(1);
        page.extend([1, 9]);
        assert_eq!(whole_page(&page), None);
        page[6..14].copy_from_slice(&960u64.to_le_bytes());
        assert_eq!(whole_page(&page), Some(960));
        assert_eq!(whole_page(&page[..28]), None, "its body is missing");
    }
}
