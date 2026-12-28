//! Measured GPUI types and the buffers used at the native boundary.

use super::*;

pub(super) type Div = unsafe extern "C" fn(*mut u8, *const Location) -> *mut u8;
pub(super) type Step = unsafe extern "C" fn(*mut u8, *mut u8) -> *mut u8;
pub(super) type Gap = unsafe extern "C" fn(*mut u8, *mut u8, f32) -> *mut u8;
pub(super) type Push = unsafe extern "C" fn(*mut u8, *mut u8);
pub(super) type IntoAny = unsafe extern "C" fn(*mut u8, *mut u8, *const Location) -> *mut u8;
pub(super) type MakeString = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
/// The third argument points at an owned `SharedString` passed indirectly by value. The builder moves it into the Text.
pub(super) type TextNew = unsafe extern "C" fn(*mut u8, u16, *mut u8, *const Location) -> *mut u8;
pub(super) type SwitchNew = unsafe extern "C" fn(*mut u8, *const u8, usize, bool) -> *mut u8;
/// The third argument points at an owned `SharedString` passed indirectly by value. The builder moves it into the Field.
pub(super) type WithText = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8) -> *mut u8;
pub(super) type Notify = unsafe extern "C" fn(*mut u8, u32, u32);
pub(super) type Selected = unsafe extern "C" fn(u32) -> u32;
pub(super) type StyleOf = unsafe extern "C" fn(*mut u8) -> *mut u8;
pub(super) type New = unsafe extern "C" fn(*mut u8) -> *mut u8;
pub(super) type ClickableNew = unsafe extern "C" fn(*mut u8, *const u8, usize, *mut u8) -> *mut u8;
pub(super) type ThemeOf = unsafe extern "C" fn(*mut u8) -> *const u8;

/// Discord's gpui builders. [`prepare`] only fills this in once each address holds the exact code measured
/// (`native_map::holds`), so the signature its type spells out and the sizes and offsets in `native_map` are the ones
/// it uses. They are UI code: call them on Discord's UI thread, inside a render or an event it dispatches.
pub(super) struct Builders {
    pub(super) div: Div,
    pub(super) flex: Step,
    pub(super) flex_col: Step,
    pub(super) gap: Gap,
    pub(super) push_child: Push,
    pub(super) div_into_any: IntoAny,
    pub(super) shared_string: MakeString,
    pub(super) text_new: TextNew,
    pub(super) text_into_any: IntoAny,
    pub(super) switch_new: SwitchNew,
    pub(super) switch_label: WithText,
    pub(super) switch_description: WithText,
    pub(super) switch_into_any: IntoAny,
    pub(super) app_notify: Notify,
    pub(super) style_of: StyleOf,
    pub(super) card_new: New,
    pub(super) card_push: Push,
    pub(super) card_into_any: IntoAny,
    pub(super) divider_new: New,
    pub(super) divider_into_any: IntoAny,
    pub(super) clickable_new: ClickableNew,
    pub(super) clickable_into_any: IntoAny,
    pub(super) icon_into_any: IntoAny,
    pub(super) theme_of: ThemeOf,
    pub(super) interactivity_of: StyleOf,
}

/// A value a builder writes, with room to spare past its measured size so a mismeasured size can't run over the heap
#[repr(C, align(16))]
pub(super) struct Buf<const N: usize> {
    pub(super) bytes: [u8; N],
    pub(super) _spare: [u8; SPARE],
}

pub(super) const SPARE: usize = 0x100;

impl<const N: usize> Buf<N> {
    pub(super) fn new() -> Box<Self> {
        Box::new(Self { bytes: [0; N], _spare: [0; SPARE] })
    }

    pub(super) fn ptr(&mut self) -> *mut u8 {
        self.bytes.as_mut_ptr()
    }
}

/// A finished element, ready to be a child
pub(super) type Element = Box<Buf<ANY_SIZE>>;

#[derive(Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Located {
    pub(super) builders: Vec<u32>,
    pub(super) layouts: Vec<u32>,
    pub(super) hitbox: Option<u32>,
    #[serde(default)]
    pub(super) icons: Option<Vec<Option<u16>>>,
    #[serde(default)]
    pub(super) wayland_input: Option<u32>,
    #[serde(default)]
    pub(super) x11_input: Option<u32>,
}
