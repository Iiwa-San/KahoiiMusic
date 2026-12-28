use crate::player;
use once_cell::sync::Lazy;
use std::sync::mpsc::{self, Sender};
use windows::core::HSTRING;
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::Playback::MediaPlayer;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Storage::StorageFile;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

enum SmtcCmd {
    UpdateMetadata {
        title: String,
        artist: String,
        thumb: String,
        duration_ms: i64,
    },
    UpdatePlaybackState {
        has_track: bool,
        is_playing: bool,
        can_next: bool,
        can_prev: bool,
        position_ms: i64,
        duration_ms: i64,
    },
    Clear,
}

static SMTC_TX: Lazy<Sender<SmtcCmd>> = Lazy::new(spawn_smtc_thread);

pub fn ensure_started() {
    Lazy::force(&SMTC_TX);
}

pub fn update_metadata(title: &str, artist: &str, thumb: &str, duration_ms: i64) {
    ensure_started();
    let _ = SMTC_TX.send(SmtcCmd::UpdateMetadata {
        title: title.to_owned(),
        artist: artist.to_owned(),
        thumb: thumb.to_owned(),
        duration_ms,
    });
}

pub fn update_playback_state(
    has_track: bool,
    is_playing: bool,
    can_next: bool,
    can_prev: bool,
    position_ms: i64,
    duration_ms: i64,
) {
    ensure_started();
    let _ = SMTC_TX.send(SmtcCmd::UpdatePlaybackState {
        has_track,
        is_playing,
        can_next,
        can_prev,
        position_ms,
        duration_ms,
    });
}

pub fn clear() {
    ensure_started();
    let _ = SMTC_TX.send(SmtcCmd::Clear);
}

fn apply_metadata(
    smtc: &SystemMediaTransportControls,
    title: &str,
    artist: &str,
    thumb: &str,
    duration_ms: i64,
) {
    let Ok(updater) = smtc.DisplayUpdater() else {
        return;
    };
    let _ = updater.SetType(MediaPlaybackType::Music);
    if let Ok(props) = updater.MusicProperties() {
        let display_title = if title.trim().is_empty() {
            "KahoiiMusic"
        } else {
            title.trim()
        };
        let display_artist = if artist.trim().is_empty() {
            "KahoiiMusic"
        } else {
            artist.trim()
        };
        let _ = props.SetTitle(&HSTRING::from(display_title));
        let _ = props.SetArtist(&HSTRING::from(display_artist));
        let _ = props.SetAlbumTitle(&HSTRING::from("KahoiiMusic"));
    }

    if !thumb.trim().is_empty() {
        let trimmed = thumb.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            if let Ok(uri) = Uri::CreateUri(&HSTRING::from(trimmed)) {
                if let Ok(stream_ref) = RandomAccessStreamReference::CreateFromUri(&uri) {
                    let _ = updater.SetThumbnail(&stream_ref);
                }
            }
        } else if let Ok(file_op) = StorageFile::GetFileFromPathAsync(&HSTRING::from(trimmed)) {
            if let Ok(file) = file_op.get() {
                if let Ok(stream_ref) = RandomAccessStreamReference::CreateFromFile(&file) {
                    let _ = updater.SetThumbnail(&stream_ref);
                }
            }
        }
    }

    let _ = updater.Update();
    if duration_ms > 0 {
        apply_timeline(smtc, 0, duration_ms);
    }
}

fn apply_timeline(smtc: &SystemMediaTransportControls, pos_ms: i64, dur_ms: i64) {
    if dur_ms <= 0 {
        return;
    }
    if let Ok(tl) = SystemMediaTransportControlsTimelineProperties::new() {
        let _ = tl.SetStartTime(TimeSpan { Duration: 0 });
        let _ = tl.SetMinSeekTime(TimeSpan { Duration: 0 });
        let _ = tl.SetEndTime(TimeSpan {
            Duration: dur_ms * 10_000,
        });
        let _ = tl.SetMaxSeekTime(TimeSpan {
            Duration: dur_ms * 10_000,
        });
        let _ = tl.SetPosition(TimeSpan {
            Duration: pos_ms.clamp(0, dur_ms) * 10_000,
        });
        let _ = smtc.UpdateTimelineProperties(&tl);
    }
}

fn spawn_smtc_thread() -> Sender<SmtcCmd> {
    let (tx, rx) = mpsc::channel::<SmtcCmd>();
    std::thread::Builder::new()
        .name("kahoii-smtc".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let mp = match MediaPlayer::new() {
                Ok(p) => p,
                Err(_) => {
                    while rx.recv().is_ok() {}
                    return;
                }
            };
            if let Ok(cm) = mp.CommandManager() {
                let _ = cm.SetIsEnabled(false);
            }
            let Ok(smtc) = mp.SystemMediaTransportControls() else {
                while rx.recv().is_ok() {}
                return;
            };

            let _ = smtc.SetIsEnabled(true);
            let _ = smtc.SetIsPlayEnabled(true);
            let _ = smtc.SetIsPauseEnabled(true);
            let _ = smtc.SetIsNextEnabled(true);
            let _ = smtc.SetIsPreviousEnabled(true);
            let _ = smtc.SetIsStopEnabled(true);
            let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);

            let handler: TypedEventHandler<
                SystemMediaTransportControls,
                SystemMediaTransportControlsButtonPressedEventArgs,
            > = TypedEventHandler::new(|_, args: &Option<SystemMediaTransportControlsButtonPressedEventArgs>| {
                if let Some(arg) = args.as_ref() {
                    if let Ok(btn) = arg.Button() {
                        match btn {
                            SystemMediaTransportControlsButton::Play => player::play(),
                            SystemMediaTransportControlsButton::Pause => player::pause(),
                            SystemMediaTransportControlsButton::Next => player::play_next(false),
                            SystemMediaTransportControlsButton::Previous => {
                                player::play_previous(false)
                            }
                            SystemMediaTransportControlsButton::Stop => player::stop_and_clear(),
                            _ => {}
                        }
                    }
                }
                Ok(())
            });
            let _token = smtc.ButtonPressed(&handler);

            while let Ok(cmd) = rx.recv() {
                match cmd {
                    SmtcCmd::UpdateMetadata {
                        title,
                        artist,
                        thumb,
                        duration_ms,
                    } => {
                        let _ = smtc.SetIsEnabled(true);
                        apply_metadata(&smtc, &title, &artist, &thumb, duration_ms);
                    }
                    SmtcCmd::UpdatePlaybackState {
                        has_track,
                        is_playing,
                        can_next,
                        can_prev,
                        position_ms,
                        duration_ms,
                    } => {
                        let _ = smtc.SetIsNextEnabled(can_next);
                        let _ = smtc.SetIsPreviousEnabled(can_prev);
                        let status = if !has_track {
                            MediaPlaybackStatus::Closed
                        } else if is_playing {
                            MediaPlaybackStatus::Playing
                        } else {
                            MediaPlaybackStatus::Paused
                        };
                        let _ = smtc.SetPlaybackStatus(status);
                        if has_track && duration_ms > 0 {
                            apply_timeline(&smtc, position_ms, duration_ms);
                        }
                    }
                    SmtcCmd::Clear => {
                        if let Ok(updater) = smtc.DisplayUpdater() {
                            let _ = updater.ClearAll();
                            let _ = updater.Update();
                        }
                        let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
                    }
                }
            }
            drop(mp);
        })
        .expect("spawn smtc thread");
    tx
}
