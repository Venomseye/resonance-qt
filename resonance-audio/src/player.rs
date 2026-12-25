//! GStreamer playback engine (playbin) with gapless support.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gst::glib;
use gst::prelude::*;
use gst_audio::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Paused,
    Playing,
}

#[derive(Debug)]
pub enum PlayerEvent {
    /// The stream ended and no gapless successor was queued.
    Eos,
    /// playbin switched to the queued next URI without a gap.
    GaplessAdvanced,
    Error(String),
    State(PlayState),
    DurationChanged,
    /// Normalized log-spaced band levels (0..1), emitted when the matching
    /// audio is actually heard.
    Spectrum(Vec<f32>),
}

/// FFT resolution of the analyzer (linear bins before log mapping).
const ANALYZER_BINS: u32 = 1024;
const SPECTRUM_INTERVAL: Duration = Duration::from_millis(33);

/// Verify GStreamer and playbin are usable before building the UI.
pub fn preflight() -> Result<(), String> {
    gst::init().map_err(|e| format!("GStreamer init failed: {e}"))?;
    if gst::ElementFactory::find("playbin").is_none() {
        return Err("GStreamer 'playbin' element missing. Install gstreamer1.0-plugins-base.".into());
    }
    if let Err(e) = crate::alac::register() {
        eprintln!("resonance: built-in ALAC decoder unavailable: {e}");
    }
    Ok(())
}

pub struct Player {
    playbin: gst::Element,
    next_uri: Arc<Mutex<Option<String>>>,
    switched: Arc<AtomicBool>,
    spectrum: std::cell::RefCell<Option<gst::Element>>,
    gain_wanted: std::cell::Cell<bool>,
    gain_active: std::cell::Cell<bool>,
    _watch: gst::bus::BusWatchGuard,
}

impl Player {
    pub fn new(on_event: impl Fn(PlayerEvent) + 'static) -> Result<Self, String> {
        gst::init().map_err(|e| format!("GStreamer init failed: {e}"))?;
        let playbin = gst::ElementFactory::make("playbin")
            .build()
            .map_err(|_| "GStreamer 'playbin' element missing (install gstreamer1.0-plugins-base)".to_string())?;
        // Audio only: disable video/subtitle decoding (flags = audio | soft-volume).
        playbin.set_property_from_str("flags", "audio+soft-volume");
        // Analyzer for visualizer plugins; idle (no messages) until enabled.
        // It sits before the volume stage, so levels don't depend on volume.
        let spectrum = make_spectrum();
        if let Some(sp) = &spectrum {
            playbin.set_property("audio-filter", sp);
        }
        let on_event: Rc<dyn Fn(PlayerEvent)> = Rc::new(on_event);
        let analyzer = Rc::new(std::cell::RefCell::new(resonance_core::spectrum::Analyzer::default()));

        let next_uri: Arc<Mutex<Option<String>>> = Arc::default();
        let switched = Arc::new(AtomicBool::new(false));
        {
            let next_uri = next_uri.clone();
            let switched = switched.clone();
            // Runs on a streaming thread shortly before the current track ends.
            playbin.connect("about-to-finish", false, move |args| {
                let pb = args[0].get::<gst::Element>().ok()?;
                if let Some(uri) = next_uri.lock().ok()?.take() {
                    pb.set_property("uri", uri);
                    switched.store(true, Ordering::SeqCst);
                }
                None
            });
        }

        let bus = playbin.bus().ok_or("playbin has no bus")?;
        let pb_weak = playbin.downgrade();
        let sw = switched.clone();
        // Human-readable name of a decoder GStreamer couldn't find, reported
        // just before the generic "missing a plug-in" error.
        let missing: Rc<std::cell::RefCell<Option<String>>> = Rc::default();
        let watch = bus
            .add_watch_local(move |_, msg| {
                use gst::MessageView;
                let Some(pb) = pb_weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                match msg.view() {
                    MessageView::Eos(_) => on_event(PlayerEvent::Eos),
                    MessageView::Error(e) => {
                        let _ = pb.set_state(gst::State::Null);
                        let msg = match missing.borrow_mut().take() {
                            Some(name) => format!("this format needs a decoder that isn't installed ({name})"),
                            None => e.error().to_string(),
                        };
                        on_event(PlayerEvent::Error(msg));
                    }
                    MessageView::StreamStart(_) => {
                        if sw.swap(false, Ordering::SeqCst) {
                            on_event(PlayerEvent::GaplessAdvanced);
                        }
                    }
                    MessageView::DurationChanged(_) => on_event(PlayerEvent::DurationChanged),
                    MessageView::StateChanged(s) if msg.src() == Some(pb.upcast_ref()) => {
                        let st = match s.current() {
                            gst::State::Playing => PlayState::Playing,
                            gst::State::Paused => PlayState::Paused,
                            _ => PlayState::Stopped,
                        };
                        on_event(PlayerEvent::State(st));
                    }
                    MessageView::Element(e) => match e.structure() {
                        Some(st) if st.name() == "spectrum" => schedule_spectrum(&pb, st, &analyzer, on_event.clone()),
                        Some(st) if st.name() == "missing-plugin" => {
                            *missing.borrow_mut() = st.get::<String>("name").ok();
                        }
                        _ => {}
                    },
                    _ => {}
                }
                glib::ControlFlow::Continue
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            playbin,
            next_uri,
            switched,
            spectrum: std::cell::RefCell::new(spectrum),
            gain_wanted: Default::default(),
            gain_active: Default::default(),
            _watch: watch,
        })
    }

    /// Turn spectrum analysis on/off (off costs nothing beyond a passthrough).
    pub fn set_spectrum_enabled(&self, on: bool) {
        if let Some(sp) = self.spectrum.borrow().as_ref()
            && sp.property::<bool>("post-messages") != on
        {
            sp.set_property("post-messages", on);
        }
    }

    pub fn load(&self, uri: &str) {
        let _ = self.playbin.set_state(gst::State::Null);
        self.switched.store(false, Ordering::SeqCst);
        self.set_next_uri(None);
        self.apply_filter();
        self.playbin.set_property("uri", uri);
    }

    /// Takes effect the next time a song is loaded.
    pub fn set_replaygain(&self, on: bool) {
        self.gain_wanted.set(on);
    }

    /// Swap the audio filter; only valid while the pipeline is in `Null`.
    fn apply_filter(&self) {
        let want = self.gain_wanted.get();
        if want == self.gain_active.get() {
            return;
        }
        let post = self
            .spectrum
            .borrow()
            .as_ref()
            .is_some_and(|s| s.property::<bool>("post-messages"));
        let spectrum = make_spectrum();
        if let Some(sp) = &spectrum {
            sp.set_property("post-messages", post);
        }
        let filter = if want {
            match gain_bin(spectrum.as_ref()) {
                Some(bin) => Some(bin),
                None => {
                    eprintln!("resonance: ReplayGain needs the gst-plugins-good package");
                    return;
                }
            }
        } else {
            spectrum.clone()
        };
        match &filter {
            Some(f) => self.playbin.set_property("audio-filter", f),
            None => self.playbin.set_property("audio-filter", None::<&gst::Element>),
        }
        *self.spectrum.borrow_mut() = spectrum;
        self.gain_active.set(want);
    }

    pub fn play(&self) {
        let _ = self.playbin.set_state(gst::State::Playing);
    }

    pub fn pause(&self) {
        let _ = self.playbin.set_state(gst::State::Paused);
    }

    pub fn stop(&self) {
        let _ = self.playbin.set_state(gst::State::Null);
        self.set_next_uri(None);
    }

    pub fn has_media(&self) -> bool {
        self.playbin.property::<Option<String>>("current-uri").is_some()
            || self.playbin.property::<Option<String>>("uri").is_some()
    }

    pub fn position_ms(&self) -> Option<u64> {
        self.playbin.query_position::<gst::ClockTime>().map(|t| t.mseconds())
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.playbin.query_duration::<gst::ClockTime>().map(|t| t.mseconds())
    }

    pub fn seek(&self, ms: u64) -> bool {
        self.playbin
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_mseconds(ms),
            )
            .is_ok()
    }

    /// `volume` is perceptual (cubic) 0.0 ..= 1.0.
    pub fn set_volume(&self, volume: f64, muted: bool) {
        if let Some(sv) = self.playbin.dynamic_cast_ref::<gst_audio::StreamVolume>() {
            sv.set_volume(gst_audio::StreamVolumeFormat::Cubic, volume.clamp(0.0, 1.0));
            sv.set_mute(muted);
        }
    }

    /// URI to switch to gaplessly when the current track ends.
    pub fn set_next_uri(&self, uri: Option<String>) {
        if let Ok(mut g) = self.next_uri.lock() {
            *g = uri;
        }
    }
}

fn make_spectrum() -> Option<gst::Element> {
    gst::ElementFactory::make("spectrum")
        .property("bands", ANALYZER_BINS)
        .property("threshold", resonance_core::spectrum::FLOOR_DB as i32)
        .property("interval", SPECTRUM_INTERVAL.as_nanos() as u64)
        .property("post-messages", false)
        .build()
        .ok()
}

/// convert → rgvolume → rglimiter → convert [→ spectrum], as one element.
fn gain_bin(spectrum: Option<&gst::Element>) -> Option<gst::Element> {
    let make = |name: &str| gst::ElementFactory::make(name).build().ok();
    let volume = make("rgvolume")?;
    // Per-track gain: album gain would leave shuffled songs uneven.
    volume.set_property("album-mode", false);
    let mut chain = vec![make("audioconvert")?, volume, make("rglimiter")?, make("audioconvert")?];
    chain.extend(spectrum.cloned());
    let bin = gst::Bin::new();
    bin.add_many(chain.iter()).ok()?;
    gst::Element::link_many(chain.iter()).ok()?;
    for (element, pad) in [(chain.first()?, "sink"), (chain.last()?, "src")] {
        let ghost = gst::GhostPad::builder_with_target(&element.static_pad(pad)?).ok()?.name(pad).build();
        bin.add_pad(&ghost).ok()?;
    }
    Some(bin.upcast())
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

/// Convert a `spectrum` message to bands and deliver it when its audio
/// reaches the speakers (messages are posted ahead of playback by the
/// sink's buffering latency).
fn schedule_spectrum(
    pb: &gst::Element,
    st: &gst::StructureRef,
    analyzer: &std::cell::RefCell<resonance_core::spectrum::Analyzer>,
    on_event: Rc<dyn Fn(PlayerEvent)>,
) {
    let Ok(list) = st.get::<gst::List>("magnitude") else {
        return;
    };
    let mags: Vec<f32> = list.iter().filter_map(|v| v.get::<f32>().ok()).collect();
    let rate = pb
        .property::<Option<gst::Element>>("audio-filter")
        .and_then(|f| f.static_pad("sink"))
        .and_then(|p| p.current_caps())
        .and_then(|c| c.structure(0).and_then(|s| s.get::<i32>("rate").ok()))
        .unwrap_or(44_100) as u32;
    let bands = analyzer
        .borrow_mut()
        .process(&mags, rate, SPECTRUM_INTERVAL.as_secs_f32());

    let running = st.get::<u64>("running-time").ok();
    let duration = st.get::<u64>("duration").unwrap_or(0);
    let now = pb
        .clock()
        .zip(pb.base_time())
        .map(|(c, b)| c.time().nseconds().saturating_sub(b.nseconds()));
    let delay_ns = match (running, now) {
        (Some(r), Some(n)) => (r + duration / 2).saturating_sub(n),
        _ => 0,
    };
    let delay = Duration::from_nanos(delay_ns.min(1_000_000_000));
    if delay.is_zero() {
        on_event(PlayerEvent::Spectrum(bands));
    } else {
        glib::timeout_add_local_once(delay, move || on_event(PlayerEvent::Spectrum(bands)));
    }
}
