// What the analyser finds, handed over one list at a time.
#include "analyzer/audio_analysis.h"
#include "analyzer/mel_spectrogram.h"
#include "analyzer/resampler.h"

using namespace bitchord::smart;
using Told = void (*)(void* to, int what, const double* values, size_t count, const char* text);
using Given = void (*)(void* to, const float* values, size_t count);

static void Levels(Told told, void* to, int what, const std::vector<EnergyPoint>& curve) {
  std::vector<double> flat;
  flat.reserve(curve.size() * 2);
  for (const EnergyPoint& p : curve) { flat.push_back(p.time); flat.push_back(p.energy); }
  told(to, what, flat.data(), flat.size(), "");
}
static void Cues(Told told, void* to, int what, const std::vector<MixCuePoint>& cues) {
  for (const MixCuePoint& c : cues) { const double v[] = {c.time, c.score}; told(to, what, v, 2, c.type.c_str()); }
}

extern "C" void bitchord_measure(const float* samples, size_t count, double rate, double seconds, void* to, Told told) {
  try {
    const AnalysisResult r = AnalyzeAudio(std::vector<float>(samples, samples + count), rate, seconds);
    const double one[] = {r.duration, r.bpm, r.beat_interval, r.first_beat, r.beat_confidence, r.key_confidence, r.audible_start_time, r.pickup_time, r.intro_end_time,
                          r.outro_start_time, r.content_end_time, r.mix_in_time, r.mix_out_time, r.vocal_probability};
    told(to, 0, one, sizeof(one) / sizeof(one[0]), r.key.c_str());
    told(to, 1, r.downbeats.data(), r.downbeats.size(), "");
    told(to, 2, r.phrase_boundaries.data(), r.phrase_boundaries.size(), "");
    told(to, 3, r.vocal_activity_mask.data(), r.vocal_activity_mask.size(), "");
    Levels(told, to, 4, r.energy_curve);
    Levels(told, to, 5, r.low_energy_curve);
    Cues(told, to, 6, r.mix_in_candidates);
    Cues(told, to, 7, r.mix_out_candidates);
  } catch (...) {
  }
}
extern "C" void bitchord_resample(const float* samples, size_t count, double from, double to_rate, void* to, Given given) {
  try {
    const std::vector<float> v = Resample(std::vector<float>(samples, samples + count), from, to_rate);
    given(to, v.data(), v.size());
  } catch (...) {
  }
}
extern "C" void bitchord_mels(const float* samples, size_t count, void* to, Given given) {
  try {
    const BeatSpectrogram s = ComputeBeatSpectrogram(std::vector<float>(samples, samples + count), kBeatSpectrogramSampleRate);
    given(to, s.values.data(), s.values.size());
  } catch (...) {
  }
}
