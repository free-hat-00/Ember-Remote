//! Android / Fire TV keycodes used by the remote.

pub const HOME: i32 = 3;
pub const BACK: i32 = 4;
pub const DPAD_UP: i32 = 19;
pub const DPAD_DOWN: i32 = 20;
pub const DPAD_LEFT: i32 = 21;
pub const DPAD_RIGHT: i32 = 22;
pub const DPAD_CENTER: i32 = 23;
pub const VOLUME_UP: i32 = 24;
pub const VOLUME_DOWN: i32 = 25;
pub const POWER: i32 = 26;
pub const MENU: i32 = 82;
pub const SEARCH: i32 = 84;
pub const MEDIA_PLAY_PAUSE: i32 = 85;
pub const MEDIA_STOP: i32 = 86;
pub const MEDIA_REWIND: i32 = 89;
pub const MEDIA_FAST_FORWARD: i32 = 90;
pub const MUTE: i32 = 164;
pub const CHANNEL_UP: i32 = 166;
pub const CHANNEL_DOWN: i32 = 167;
pub const SLEEP: i32 = 223;
pub const WAKEUP: i32 = 224;

pub fn key_name(code: i32) -> &'static str {
    match code {
        HOME => "Home",
        BACK => "Back",
        DPAD_UP => "Up",
        DPAD_DOWN => "Down",
        DPAD_LEFT => "Left",
        DPAD_RIGHT => "Right",
        DPAD_CENTER => "OK",
        VOLUME_UP => "Volume up",
        VOLUME_DOWN => "Volume down",
        POWER => "Power",
        MENU => "Menu",
        SEARCH => "Search",
        MEDIA_PLAY_PAUSE => "Play / pause",
        MEDIA_STOP => "Stop",
        MEDIA_REWIND => "Rewind",
        MEDIA_FAST_FORWARD => "Fast forward",
        MUTE => "Mute",
        CHANNEL_UP => "Channel up",
        CHANNEL_DOWN => "Channel down",
        SLEEP => "Sleep",
        WAKEUP => "Wake",
        _ => "Key",
    }
}
