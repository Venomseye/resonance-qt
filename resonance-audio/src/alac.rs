//! Built-in ALAC (Apple Lossless) decoder for GStreamer, backed by the
//! pure-Rust Symphonia decoder.
//!
//! Apple Lossless `.m4a` files are common (iTunes / Apple Music rips), but
//! the only GStreamer ALAC decoder lives in gst-libav (FFmpeg), which is
//! often missing. Registering this element in-process lets `playbin` decode
//! ALAC with no extra system packages, including inside the AppImage.

use std::sync::Mutex;

use gst::glib;
use gst::prelude::*;
use gst::subclass::prelude::*;
use gst_audio::prelude::*;
use gst_audio::subclass::prelude::*;
use symphonia_codec_alac::AlacDecoder;
use symphonia_core::audio::{Channels, Position};
use symphonia_core::codecs::audio::well_known::CODEC_ID_ALAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder as _, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

pub const ELEMENT_NAME: &str = "resonancealacdec";

/// Register the element so decodebin/playbin can auto-plug it. Ranked
/// SECONDARY: an installed system decoder (e.g. avdec_alac) still wins.
pub fn register() -> Result<(), glib::BoolError> {
    gst::Element::register(None, ELEMENT_NAME, gst::Rank::SECONDARY, AlacDec::static_type())
}

glib::wrapper! {
    pub struct AlacDec(ObjectSubclass<imp::AlacDec>)
        @extends gst_audio::AudioDecoder, gst::Element, gst::Object;
}

/// Bit depth from an ALAC magic cookie (optionally wrapped in `frma`/`alac`
/// atoms, exactly as Symphonia accepts it).
fn cookie_bit_depth(mut c: &[u8]) -> Option<u8> {
    if c.len() >= 12 && &c[4..8] == b"frma" {
        c = &c[12..];
    }
    if c.len() >= 12 && &c[4..8] == b"alac" {
        c = &c[12..];
    }
    (c.len() >= 24).then(|| c[5])
}

/// GStreamer channel positions for Symphonia's channel layout. Symphonia
/// orders planes by increasing position bit, which matches the WAVE order.
fn gst_positions(channels: &Channels) -> Option<Vec<gst_audio::AudioChannelPosition>> {
    use gst_audio::AudioChannelPosition as P;
    let Channels::Positioned(mask) = channels else {
        return None;
    };
    let table = [
        (Position::FRONT_LEFT, P::FrontLeft),
        (Position::FRONT_RIGHT, P::FrontRight),
        (Position::FRONT_CENTER, P::FrontCenter),
        (Position::LFE1, P::Lfe1),
        (Position::REAR_LEFT, P::RearLeft),
        (Position::REAR_RIGHT, P::RearRight),
        (Position::FRONT_LEFT_CENTER, P::FrontLeftOfCenter),
        (Position::FRONT_RIGHT_CENTER, P::FrontRightOfCenter),
        (Position::REAR_CENTER, P::RearCenter),
        (Position::SIDE_LEFT, P::SideLeft),
        (Position::SIDE_RIGHT, P::SideRight),
    ];
    let known = table.iter().fold(Position::empty(), |acc, (p, _)| acc | *p);
    if !known.contains(*mask) {
        return None; // a position we don't map: fall back to unpositioned
    }
    Some(
        table
            .iter()
            .filter(|(p, _)| mask.contains(*p))
            .map(|(_, g)| *g)
            .collect(),
    )
}

mod imp {
    use super::*;

    struct State {
        decoder: AlacDecoder,
        channels: usize,
        sixteen_bit: bool,
    }

    #[derive(Default)]
    pub struct AlacDec {
        state: Mutex<Option<State>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AlacDec {
        const NAME: &'static str = "ResonanceAlacDec";
        type Type = super::AlacDec;
        type ParentType = gst_audio::AudioDecoder;
    }

    impl ObjectImpl for AlacDec {}
    impl GstObjectImpl for AlacDec {}

    impl ElementImpl for AlacDec {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static META: std::sync::LazyLock<gst::subclass::ElementMetadata> = std::sync::LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "Apple Lossless (ALAC) decoder",
                    "Codec/Decoder/Audio",
                    "Decodes Apple Lossless audio using Symphonia",
                    "Resonance",
                )
            });
            Some(&META)
        }

        fn pad_templates() -> &'static [gst::PadTemplate] {
            static PADS: std::sync::LazyLock<Vec<gst::PadTemplate>> = std::sync::LazyLock::new(|| {
                let sink_caps = gst::Caps::builder("audio/x-alac").build();
                let src_caps = gst_audio::AudioCapsBuilder::new_interleaved()
                    .format_list([gst_audio::AudioFormat::S16le, gst_audio::AudioFormat::S32le])
                    .build();
                vec![
                    gst::PadTemplate::new("sink", gst::PadDirection::Sink, gst::PadPresence::Always, &sink_caps)
                        .expect("sink template"),
                    gst::PadTemplate::new("src", gst::PadDirection::Src, gst::PadPresence::Always, &src_caps)
                        .expect("src template"),
                ]
            });
            PADS.as_ref()
        }
    }

    impl AudioDecoderImpl for AlacDec {
        fn stop(&self) -> Result<(), gst::ErrorMessage> {
            *self.state.lock().unwrap() = None;
            Ok(())
        }

        fn set_format(&self, caps: &gst::Caps) -> Result<(), gst::LoggableError> {
            let s = caps
                .structure(0)
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "empty caps"))?;
            let codec_data = s
                .get::<gst::Buffer>("codec_data")
                .map_err(|_| gst::loggable_error!(gst::CAT_RUST, "ALAC caps without codec_data"))?;
            let map = codec_data
                .map_readable()
                .map_err(|_| gst::loggable_error!(gst::CAT_RUST, "unreadable codec_data"))?;
            let cookie = map.as_slice();
            let bit_depth =
                cookie_bit_depth(cookie).ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "short ALAC cookie"))?;

            let mut params = AudioCodecParameters::new();
            params
                .for_codec(CODEC_ID_ALAC)
                .with_extra_data(cookie.to_vec().into_boxed_slice());
            let decoder = AlacDecoder::try_new(&params, &AudioDecoderOptions::default())
                .map_err(|e| gst::loggable_error!(gst::CAT_RUST, "ALAC init failed: {e}"))?;

            let out = decoder.codec_params();
            let rate = out
                .sample_rate
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "no sample rate"))?;
            let layout = out
                .channels
                .clone()
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "no channels"))?;
            let channels = layout.count();
            let sixteen_bit = bit_depth <= 16;
            let format = if sixteen_bit {
                gst_audio::AudioFormat::S16le
            } else {
                gst_audio::AudioFormat::S32le
            };
            let positions = if channels > 2 { gst_positions(&layout) } else { None };
            let mut info = gst_audio::AudioInfo::builder(format, rate, channels as u32);
            if let Some(p) = &positions {
                info = info.positions(p);
            } else if channels > 2 {
                info = info.flags(gst_audio::AudioFlags::UNPOSITIONED);
            }
            let info = info
                .build()
                .map_err(|e| gst::loggable_error!(gst::CAT_RUST, "audio info: {e}"))?;
            self.obj()
                .set_output_format(&info)
                .map_err(|e| gst::loggable_error!(gst::CAT_RUST, "set_output_format: {e:?}"))?;

            *self.state.lock().unwrap() = Some(State {
                decoder,
                channels,
                sixteen_bit,
            });
            Ok(())
        }

        fn handle_frame(&self, buffer: Option<&gst::Buffer>) -> Result<gst::FlowSuccess, gst::FlowError> {
            let Some(buffer) = buffer else {
                return Ok(gst::FlowSuccess::Ok);
            }; // drain: nothing buffered
            let out = {
                let mut guard = self.state.lock().unwrap();
                let state = guard.as_mut().ok_or(gst::FlowError::NotNegotiated)?;
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let packet = PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, map.as_slice());
                match state.decoder.decode_ref(&packet) {
                    Ok(decoded) => {
                        let samples = decoded.frames() * state.channels;
                        let mut bytes = Vec::with_capacity(samples * if state.sixteen_bit { 2 } else { 4 });
                        if state.sixteen_bit {
                            let mut tmp = vec![0i16; samples];
                            decoded.copy_to_slice_interleaved(&mut tmp);
                            tmp.iter().for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
                        } else {
                            let mut tmp = vec![0i32; samples];
                            decoded.copy_to_slice_interleaved(&mut tmp);
                            tmp.iter().for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
                        }
                        Some(bytes)
                    }
                    Err(e) => {
                        gst::warning!(gst::CAT_RUST, imp = self, "dropping undecodable ALAC packet: {e}");
                        None
                    }
                }
            };
            let out = out.filter(|b| !b.is_empty()).map(gst::Buffer::from_mut_slice);
            self.obj().finish_frame(out, 1)
        }

        fn flush(&self, _hard: bool) {
            if let Some(s) = self.state.lock().unwrap().as_mut() {
                s.decoder.reset();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decode the bundled ALAC fixture through a real playbin pipeline and
    /// compare the PCM with the WAV it was encoded from (lossless ⇒ equal).
    #[test]
    fn decodes_alac_m4a_bit_exact() {
        gst::init().unwrap();
        register().unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let decode = |file: &str| -> (Vec<u8>, String) {
            let uri = resonance_core::library::path_to_uri(&dir.join(file));
            let pipeline = gst::parse::launch(&format!(
                "uridecodebin uri={uri} ! audioconvert ! audio/x-raw,format=S16LE,channels=2 ! appsink name=out sync=false"
            ))
            .unwrap()
            .downcast::<gst::Pipeline>()
            .unwrap();
            let sink = pipeline.by_name("out").unwrap();
            let decoders = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
            {
                let d = decoders.clone();
                pipeline.connect_deep_element_added(move |_, _, el| {
                    if let Some(f) = el.factory() {
                        d.lock().unwrap().push(f.name().to_string());
                    }
                });
            }
            pipeline.set_state(gst::State::Playing).unwrap();
            let mut pcm = Vec::new();
            loop {
                let sample = sink.emit_by_name::<Option<gst::Sample>>("pull-sample", &[]);
                let Some(sample) = sample else { break };
                pcm.extend_from_slice(sample.buffer().unwrap().map_readable().unwrap().as_slice());
            }
            let bus = pipeline.bus().unwrap();
            let err = bus.pop_filtered(&[gst::MessageType::Error]);
            pipeline.set_state(gst::State::Null).unwrap();
            assert!(err.is_none(), "{file}: {err:?}");
            (pcm, decoders.lock().unwrap().join(","))
        };
        let (alac, used) = decode("alac_1s.m4a");
        let (wav, _) = decode("alac_1s_source.wav");
        assert!(
            used.contains(ELEMENT_NAME) || used.contains("avdec_alac"),
            "decoders: {used}"
        );
        assert!(alac.len() > 100_000, "too little audio: {}", alac.len());
        assert_eq!(alac.len(), wav.len(), "length differs");
        assert!(alac == wav, "decoded ALAC is not bit-identical to the source");
    }

    #[test]
    fn cookie_bit_depth_handles_atom_wrappers() {
        let config = [
            0, 0, 16, 0, 0, 24, 40, 10, 14, 2, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 172, 68,
        ];
        assert_eq!(cookie_bit_depth(&config), Some(24));
        let mut alac_atom = vec![0, 0, 0, 36, b'a', b'l', b'a', b'c', 0, 0, 0, 0];
        alac_atom.extend_from_slice(&config);
        assert_eq!(cookie_bit_depth(&alac_atom), Some(24));
        assert_eq!(cookie_bit_depth(&[0; 10]), None);
    }
}
