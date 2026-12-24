//! Turns a song's bytes into samples: two channels of floats, at the rate the song was made at.
use crate::dsp::to_stereo;
use crate::input::Web;
use crate::pieces::Pieces;
use bcore::pieces::Plan;
use bcore::stream::{Format, Stream};
use bcore::Res;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioCodecId, AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};
use unsafe_libopus as raw;

struct Opus { st: *mut raw::OpusMSDecoder, ch: usize, buf: Vec<f32> }
// It is only ever used by whoever holds the decoder.
unsafe impl Send for Opus {}
impl Opus {
    fn new(p: &AudioCodecParameters) -> Res<Opus> {
        let head = p.extra_data.as_deref().unwrap_or(&[]);
        let ch = head.get(9).copied().map(usize::from).or(p.channels.as_ref().map(|c| c.count())).unwrap_or(2).clamp(1, 8);
        let gain = head.get(16..18).map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
        // Files with more than two channels say how they are paired up.
        let (streams, coupled, map) = match head.get(18) {
            Some(f) if *f != 0 && head.len() >= 21 + ch => (head[19] as i32, head[20] as i32, head[21..21 + ch].to_vec()),
            _ if ch <= 2 => (1, ch as i32 - 1, vec![0, 1]),
            _ => return Err("This song's channels are not described".into()),
        };
        let mut err = 0;
        let st = unsafe { raw::opus_multistream_decoder_create(48000, ch as i32, streams, coupled, map.as_ptr(), &mut err) };
        if st.is_null() || err != 0 { return Err(format!("Opus would not start ({err})")) }
        if gain != 0 { unsafe { raw::opus_multistream_decoder_ctl_impl(st, raw::OPUS_SET_GAIN_REQUEST, unsafe_libopus::varargs!(gain as i32)) }; }
        Ok(Opus { st, ch, buf: vec![0.0; 5760 * ch] })
    }
    fn decode(&mut self, data: &[u8]) -> Option<&[f32]> {
        let n = unsafe { raw::opus_multistream_decode_float(self.st, data.as_ptr(), data.len() as i32, self.buf.as_mut_ptr(), 5760, 0) };
        (n >= 0).then(|| &self.buf[..n as usize * self.ch])
    }
    fn reset(&mut self) { unsafe { raw::opus_multistream_decoder_ctl_impl(self.st, raw::OPUS_RESET_STATE, unsafe_libopus::varargs!()) }; }
}
impl Drop for Opus { fn drop(&mut self) { unsafe { raw::opus_multistream_decoder_destroy(self.st) } } }

enum Codec { Any(Box<dyn AudioDecoder>), Opus(Opus) }
pub struct Decoder {
    from: Box<dyn FormatReader>,
    codec: Codec,
    track: u32,
    tb: TimeBase,
    pub rate: u32,
    pub seconds: Option<f64>,
    pub format: Format,
    /// Samples before this moment are left out.
    until: f64,
    raw: Vec<f32>,
    misses: u32,
    ended: bool,
    again: Again,
    /// When the first sound of it is heard, if its own clock isn't to be gone by, and how far that clock is off.
    starts: Option<f64>,
    off: f64,
    in_pieces: bool,
}
/// Opens it anew near a moment, and says whether it has to be moved to that moment still.
type Again = Box<dyn Fn(f64) -> Res<(Decoder, bool)> + Send>;
fn name(id: AudioCodecId) -> &'static str {
    match id {
        CODEC_ID_OPUS => "opus", CODEC_ID_AAC => "aac", CODEC_ID_VORBIS => "vorbis", CODEC_ID_FLAC => "flac", CODEC_ID_ALAC => "alac",
        CODEC_ID_MP3 => "mp3", CODEC_ID_MP2 => "mp2", CODEC_ID_AC3 => "ac3", CODEC_ID_EAC3 => "eac3", _ => "pcm",
    }
}
impl Decoder {
    /// Opens an address, or a path on this computer.
    pub fn open(s: &Stream, closed: Arc<AtomicBool>) -> Res<Decoder> {
        if let Some(kind) = s.pieces {
            let plan = Plan::fetch(&s.url, &s.headers, kind)?;
            if plan.init.is_some() || plan.pieces.len() > 1 { return Decoder::pieces(Arc::new((s.clone(), plan)), 0, closed) }
            // The list only led to a file.
            let one = Stream { url: plan.pieces[0].part.url.clone(), pieces: None, ..s.clone() };
            return Decoder::open(&one, closed);
        }
        let again = { let (s, c) = (s.clone(), closed.clone()); Box::new(move |_| Ok((Decoder::open(&s, c.clone())?, true))) };
        let mut hint = Hint::new();
        let src: Box<dyn MediaSource> = if s.url.starts_with("http") {
            Box::new(Web::open(&s.url, &s.headers, s.window, closed).map_err(|e| e.to_string())?)
        } else {
            let p = s.url.strip_prefix("file://").map_or_else(|| s.url.clone(), bcore::text::decode);
            if let Some(e) = std::path::Path::new(&p).extension().and_then(|e| e.to_str()) { hint.with_extension(e); }
            Box::new(std::fs::File::open(p).map_err(|e| e.to_string())?)
        };
        Decoder::of(src, &hint, again)
    }
    /// A song in pieces, from one of them on.
    fn pieces(of: Arc<(Stream, Plan)>, at: usize, closed: Arc<AtomicBool>) -> Res<Decoder> {
        let again = { let (o, c) = (of.clone(), closed.clone()); Box::new(move |to: f64| Ok((Decoder::pieces(o.clone(), o.1.at(to), c.clone())?, false))) };
        let src = Pieces::new(of.clone(), at, closed).map_err(|e| e.to_string())?;
        let kbps = src.kbps();
        let mut d = Decoder::of(Box::new(src), &Hint::new(), again)?;
        d.format.kbps = Some(kbps.load(Relaxed)).filter(|k| *k > 0);
        d.in_pieces = true;
        d.starts = Some(of.1.pieces[at].from);
        d.seconds = of.1.seconds().or(d.seconds);
        Ok(d)
    }
    fn of(src: Box<dyn MediaSource>, hint: &Hint, again: Again) -> Res<Decoder> {
        let whole = src.byte_len();
        let mss = MediaSourceStream::new(src, MediaSourceStreamOptions::default());
        let from = symphonia::default::get_probe().probe(hint, mss, FormatOptions::default(), MetadataOptions::default()).map_err(|e| e.to_string())?;
        let t = from.default_track(TrackType::Audio).ok_or("There is no sound in it")?;
        let Some(CodecParameters::Audio(p)) = &t.codec_params else { return Err("There is no sound in it".into()) };
        let opus = p.codec == CODEC_ID_OPUS;
        let rate = if opus { 48000 } else { p.sample_rate.unwrap_or(44100) };
        let tb = t.time_base.or(TimeBase::try_from_recip(rate)).ok_or("The song says nothing of its time")?;
        let info = from.media_info();
        let seconds = t.duration.and_then(|d| tb.calc_duration(d)).or_else(|| info.time_base?.calc_duration(info.duration?)).map(|t| t.as_secs_f64())
            .or_else(|| t.num_frames.map(|n| n as f64 / rate as f64)).filter(|s| *s > 0.0);
        let codec = if opus { Codec::Opus(Opus::new(p)?) } else {
            Codec::Any(symphonia::default::get_codecs().make_audio_decoder(p, &AudioDecoderOptions::default()).map_err(|e| e.to_string())?)
        };
        let format = Format {
            codec: Some(name(p.codec).into()),
            kbps: whole.zip(seconds).map(|(b, s)| (b as f64 * 8.0 / s / 1000.0).round() as u32).filter(|k| *k > 0),
            rate: Some(rate), bits: p.bits_per_sample.filter(|_| !matches!(p.codec, CODEC_ID_AAC | CODEC_ID_MP3 | CODEC_ID_OPUS | CODEC_ID_VORBIS)), channels: p.channels.as_ref().map(|c| c.count() as u32),
        };
        let track = t.id;
        Ok(Decoder { track, codec, tb, rate, seconds, format, until: 0.0, raw: vec![], misses: 0, ended: false, from, again, starts: None, off: 0.0, in_pieces: false })
    }
    /// The next samples, or `None` at the end.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Res<bool> {
        let r = self.more(out);
        self.ended |= !matches!(r, Ok(true));
        r
    }
    fn more(&mut self, out: &mut Vec<f32>) -> Res<bool> {
        loop {
            let p = match self.from.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(Error::ResetRequired) => return Ok(false),
                Err(e) => return Err(e.to_string()),
            };
            if p.track_id != self.track { continue }
            let at = self.tb.calc_time_saturating(p.pts).as_secs_f64();
            if let Some(s) = self.starts.take() { self.off = s - at }
            let at = at + self.off;
            // Opus needs a moment to settle, so what comes just before is decoded too.
            let (rate, s) = match &mut self.codec {
                Codec::Opus(o) => {
                    if at < self.until - 0.2 { continue }
                    let ch = o.ch;
                    let Some(s) = o.decode(&p.data) else { self.miss()?; continue };
                    to_stereo(ch, s, out);
                    (48000, s.len() / ch)
                }
                // Rare files trip the decoder up so badly that it gives up altogether; that must not stop anything else.
                Codec::Any(d) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.decode(&p).map(|b| {
                    b.copy_to_vec_interleaved(&mut self.raw);
                    (b.spec().rate(), b.spec().channels().count())
                }))).map_err(|_| "This kind of file can't be played")? {
                    Ok((rate, ch)) => {
                        to_stereo(ch, &self.raw, out);
                        (rate, self.raw.len() / ch.max(1))
                    }
                    Err(Error::DecodeError(_) | Error::ResetRequired) => { self.miss()?; continue }
                    Err(e) => return Err(e.to_string()),
                },
            };
            self.misses = 0;
            self.rate = rate;
            let early = ((self.until - at) * rate as f64).round();
            if early > 0.0 {
                if early as usize >= s { continue }
                out.drain(..early as usize * 2);
            }
            self.until = self.until.min(at);
            if !out.is_empty() { return Ok(true) }
        }
    }
    fn miss(&mut self) -> Res<()> {
        self.misses += 1;
        if self.misses > 50 { Err("The song is damaged".into()) } else { Ok(()) }
    }
    pub fn seek(&mut self, secs: f64) -> Res<()> {
        let secs = secs.max(0.0);
        let early = if matches!(self.codec, Codec::Opus(_)) { (secs - 0.1).max(0.0) } else { secs };
        let to = SeekTo::Time { time: Time::try_from_secs_f64(early).ok_or("Too far")?, track_id: Some(self.track) };
        // Some files can't be sought in once they have been read to the end; those are opened anew.
        if self.in_pieces || self.ended || self.from.seek(SeekMode::Accurate, to).is_err() {
            let to = SeekTo::Time { time: Time::try_from_secs_f64(early).ok_or("Too far")?, track_id: Some(self.track) };
            let (mut new, moves) = (self.again)(early)?;
            if moves && early > 0.0 { new.from.seek(SeekMode::Accurate, to).map_err(|e| e.to_string())?; }
            *self = new;
        }
        match &mut self.codec { Codec::Any(d) => d.reset(), Codec::Opus(o) => o.reset() }
        self.until = secs;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Four seconds, a second of each of four tones, in every kind of file the app may meet.
    fn made(ext: &str, args: &str) -> Option<String> {
        let to = std::env::temp_dir().join(format!("bitchord-{}.{ext}", args.replace([' ', '/'], "")));
        let src = "aevalsrc=0.4*sin(2*PI*t*(300+200*floor(t))):s=48000:d=4";
        let ok = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", src, "-ac", "2"]).args(args.split_whitespace()).arg(&to).status().ok()?.success();
        ok.then(|| to.to_string_lossy().into_owned())
    }
    fn hz(s: &[f32], rate: u32) -> f32 {
        let l: Vec<f32> = s.chunks(2).map(|f| f[0]).collect();
        l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (l.len() as f32 / rate as f32)
    }
    fn all(d: &mut Decoder) -> Vec<f32> {
        let (mut v, mut b) = (vec![], vec![]);
        while d.next(&mut b).unwrap() { v.extend_from_slice(&b) }
        v
    }
    #[test]
    fn every_kind_of_file_plays_and_seeks() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() { return }
        for (ext, args) in [("webm", "-c:a libopus -b:a 128k"), ("m4a", "-c:a aac -b:a 128k"), ("m4a", "-c:a aac -movflags +frag_keyframe+empty_moov+default_base_moof+dash -frag_duration 1000000"),
            ("mp3", "-c:a libmp3lame"), ("flac", "-c:a flac"), ("ogg", "-c:a libvorbis"), ("opus", "-c:a libopus"), ("m4a", "-c:a alac"), ("wav", "-ar 44100")] {
            let Some(p) = made(ext, args) else { eprintln!("no {ext} {args}"); continue };
            let mut d = Decoder::open(&Stream { url: p.clone(), ..Stream::default() }, Default::default()).unwrap_or_else(|e| panic!("{args}: {e}"));
            // A file in pieces only says how long its first piece is.
            assert!(args.contains("frag") || (d.seconds.unwrap() - 4.0).abs() < 0.1, "{args}: {:?}", d.seconds);
            let s = all(&mut d);
            let r = d.rate as usize;
            assert!((s.len() as f32 / 2.0 / r as f32 - 4.0).abs() < 0.08, "{args}: {}", s.len() / 2);
            assert!((hz(&s[r * 2 / 10..r * 18 / 10], d.rate) - 300.0).abs() < 6.0, "{args}: {}", hz(&s[r * 2 / 10..r * 18 / 10], d.rate));
            for to in [2.25, 0.5, 3.1, 0.0] {
                d.seek(to).unwrap_or_else(|e| panic!("{args} {to}: {e}"));
                let mut s = vec![];
                let mut b = vec![];
                while s.len() < r / 2 * 2 && d.next(&mut b).unwrap() { s.extend_from_slice(&b) }
                let want = 300.0 + 200.0 * (to as f32).floor();
                let got = hz(&s[r / 10..r], d.rate);
                assert!((got - want).abs() < 12.0, "{args} at {to}: {got} for {want}");
                // Where it lands is exact: the tone changes on the second.
                d.seek(0.9).unwrap();
                let mut s = vec![];
                while s.len() < r * 4 / 10 && d.next(&mut b).unwrap() { s.extend_from_slice(&b) }
                let (a, z) = (hz(&s[..r * 18 / 100 / 2 * 2], d.rate), hz(&s[r * 22 / 100 / 2 * 2..r * 4 / 10], d.rate));
                assert!((a - 300.0).abs() < 40.0 && (z - 500.0).abs() < 40.0, "{args}: {a} {z}");
            }
        }
    }
}
