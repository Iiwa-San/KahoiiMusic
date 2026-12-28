using System;
using System.Collections.Generic;

namespace KahoiiMusic.Services
{
    public class AudioEffectsConfig
    {
        public bool EqEnabled { get; set; } = false;
        public string PresetName { get; set; } = "Flat";
        public float PreampDb { get; set; } = 0f;
        public float[] BandsDb { get; set; } = new float[10];
        public bool NormalizeEnabled { get; set; } = true;
        public int CrossfadeMs { get; set; } = 2500;
        public bool VisualizerEnabled { get; set; } = true;
    }

    public class EqPresetInfo
    {
        public string Name { get; set; }
        public float PreampDb { get; set; }
        public float[] BandsDb { get; set; }
    }

    public static class AudioEffectsService
    {
        public static readonly string[] BandLabels = { "32", "64", "125", "250", "500", "1K", "2K", "4K", "8K", "16K" };

        public static event EventHandler EffectsChanged;

        static AudioEffectsService()
        {
            RustCore.RegisterEventHandler("audio_effects_changed", _ =>
            {
                RustCore.PostToUi(() => EffectsChanged?.Invoke(null, EventArgs.Empty));
            });
        }

        public static AudioEffectsConfig GetConfig()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_audio_get_effects_json());
            var cfg = RustCore.DeserializeJson<AudioEffectsConfig>(json) ?? new AudioEffectsConfig();
            if (cfg.BandsDb == null || cfg.BandsDb.Length != 10)
            {
                cfg.BandsDb = new float[10];
            }
            return cfg;
        }

        public static void SetConfig(AudioEffectsConfig cfg, bool save = true)
        {
            if (cfg == null) return;
            RustCore.EnsureInitialized();
            RustCore.kahoii_audio_set_effects_json(RustCore.ToUtf8(RustCore.SerializeJson(cfg)), save ? 1 : 0);
        }

        public static List<EqPresetInfo> GetPresets()
        {
            RustCore.EnsureInitialized();
            string json = RustCore.ConsumeUtf8(RustCore.kahoii_audio_get_presets_json());
            return RustCore.DeserializeJson<List<EqPresetInfo>>(json) ?? new List<EqPresetInfo>();
        }

        public static int ReadSpectrum(float[] buffer)
        {
            if (buffer == null || buffer.Length == 0) return 0;
            RustCore.EnsureInitialized();
            return RustCore.kahoii_audio_get_spectrum(buffer, buffer.Length);
        }
    }
}
