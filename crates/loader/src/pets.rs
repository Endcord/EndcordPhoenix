//! `ctx.ui.pet` (oneko): pets in small click-through windows kept just above Discord's, hidden while it's minimised.
//! Pixel pets (panda, puppy) trot after their leader or the pointer, and the cat moves as in oneko.js. Positions are in
//! page pixels (Discord's client area at 96 DPI), drawn at the window's scale. The pointer counts only over Discord.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOT, GW_HWNDPREV, GetAncestor, GetClientRect, GetCursorPos, GetWindow, HWND_TOP,
    IsIconic, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
    WindowFromPoint,
};

use crate::gif::{self, Picture};
use crate::guard::{self, Feature};
use crate::settings::{log_info, log_warn};

/// A pet's size in page pixels
const SIZE_PX: f64 = 32.0;
const TICK: Duration = Duration::from_millis(100);
/// How far beside its leader a pixel pet stays, and how close to its spot counts as there
const BESIDE: f64 = 34.0;
const KEEP: f64 = 6.0;
/// The cat's speed, in page pixels a tick
const CAT_SPEED: f64 = 10.0;
/// oneko.js's sprite sheet, at the commit Endcord's oneko plugin uses
const CAT_SHEET: &str = "https://raw.githubusercontent.com/adryd325/oneko.js/14bab15a755d0e35cd4ae19c931d96d306f99f42/oneko.gif";
/// The element id the cat goes by, which the other pets follow
const CAT_ID: &str = "oneko";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Spec {
    #[serde(rename_all = "camelCase")]
    Pixel {
        id: String,
        palette: HashMap<String, String>,
        frames: HashMap<String, Vec<String>>,
        follows: Vec<String>,
        speed: f64,
        sleep_after: u32,
    },
    Oneko {},
}

enum Command {
    Add { number: u32, spec: Spec },
    Remove { number: u32 },
}

static COMMANDS: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();
static CACHE: OnceLock<PathBuf> = OnceLock::new();
/// Inner None when the fetch failed
static SHEET: OnceLock<Option<Picture>> = OnceLock::new();
static FETCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Where fetched sheets are kept between starts
pub fn set_cache(folder: PathBuf) {
    _ = CACHE.set(folder);
}

/// `spec` is the JSON given to `ui.pet`. Returns the pet's number, or 0 if it isn't a pet.
pub fn add(spec: &str) -> u32 {
    if guard::tripped(Feature::Pets) {
        log_warn("pets: off on this Discord build after a crash");
        return 0;
    }
    let spec: Spec = match serde_json::from_str(spec) {
        Ok(spec) => spec,
        Err(error) => {
            log_warn(&format!("pets: not a pet: {error}"));
            return 0;
        }
    };
    if matches!(spec, Spec::Oneko {}) {
        fetch_sheet();
    }
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    send(Command::Add { number, spec });
    number
}

pub fn remove(number: u32) {
    send(Command::Remove { number });
}

fn send(command: Command) {
    let commands = COMMANDS.get_or_init(|| {
        let (sender, receiver) = channel();
        _ = std::thread::Builder::new().name("endcord-pets".into()).spawn(move || {
            let _scope = guard::enter(Feature::Pets);
            run(receiver)
        });
        Mutex::new(sender)
    });
    if let Ok(commands) = commands.lock() {
        _ = commands.send(command);
    }
}

/// Once, on its own thread: from the cache, else from GitHub with Windows' curl
fn fetch_sheet() {
    if SHEET.get().is_some() || FETCHING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    _ = std::thread::Builder::new().name("endcord-oneko".into()).spawn(|| {
        let cached = CACHE.get().map(|folder| folder.join("oneko.gif"));
        let bytes = cached.as_ref().and_then(|path| std::fs::read(path).ok()).filter(|bytes| gif::decode(bytes).is_some()).or_else(|| {
            let bytes = download(CAT_SHEET)?;
            if let Some(path) = &cached {
                _ = std::fs::create_dir_all(path.parent()?);
                _ = std::fs::write(path, &bytes);
            }
            Some(bytes)
        });
        let sheet = bytes.as_deref().and_then(gif::decode);
        match &sheet {
            Some(sheet) => log_info(&format!("pets: the cat's sheet is in ({}x{})", sheet.width, sheet.height)),
            None => log_warn("pets: couldn't load the cat. The other pets still show, and turning the cat off and on retries."),
        }
        if sheet.is_some() {
            _ = SHEET.set(sheet);
        }
        FETCHING.store(false, std::sync::atomic::Ordering::Relaxed);
    });
}

fn download(url: &str) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let output = std::process::Command::new(system.join("System32").join("curl.exe"))
        .args(["--fail", "--silent", "--location", "--max-time", "30", "--proto", "=https", url])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

/// What a pet shows this tick
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sprite {
    /// A pixel pet's frame (0 run1, 1 run2, 2 sit, 3 sleep1, 4 sleep2), mirrored when it faces left
    Frame(usize, bool),
    /// A cell of the cat's sheet, as oneko.js names it: (0, 0) top left, (-1, 0) the next to the right
    Cell(i32, i32),
}

struct PixelPet {
    /// Five 16x16 frames of RGBA, see-through where nothing is drawn
    frames: Vec<Vec<[u8; 4]>>,
    follows: Vec<String>,
    speed: f64,
    sleep_after: u32,
    idle_ticks: u32,
    step: u64,
    facing_left: bool,
    side: f64,
    last_leader_x: Option<f64>,
}

#[derive(Default)]
struct Cat {
    frame_count: u64,
    idle_time: u64,
    idle_animation: Option<&'static str>,
    idle_animation_frame: u64,
}

enum Kind {
    Pixel(Box<PixelPet>),
    Cat(Cat),
}

struct Pet {
    number: u32,
    id: String,
    kind: Kind,
    x: f64,
    y: f64,
    sprite: Sprite,
    window: Option<Canvas>,
    /// What was drawn last, so a sleeping pet isn't drawn again every tick
    drawn: Option<(Sprite, i32, i32, i32)>,
}

const FRAME_NAMES: [&str; 5] = ["run1", "run2", "sit", "sleep1", "sleep2"];

fn color(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some([(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]),
        8 => Some([(value >> 24) as u8, (value >> 16) as u8, (value >> 8) as u8, value as u8]),
        _ => None,
    }
}

impl Pet {
    fn new(number: u32, spec: Spec) -> Option<Self> {
        match spec {
            Spec::Pixel { id, palette, frames, follows, speed, sleep_after } => {
                let palette: HashMap<char, [u8; 4]> = palette.iter().filter_map(|(key, value)| Some((key.chars().next()?, color(value)?))).collect();
                let frames = FRAME_NAMES
                    .iter()
                    .map(|name| {
                        let rows = frames.get(*name)?;
                        let mut pixels = vec![[0u8; 4]; 256];
                        for (y, row) in rows.iter().take(16).enumerate() {
                            for (x, cell) in row.chars().take(16).enumerate() {
                                pixels[y * 16 + x] = palette.get(&cell).copied().unwrap_or([0; 4]);
                            }
                        }
                        Some(pixels)
                    })
                    .collect::<Option<Vec<_>>>()?;
                let pixel = PixelPet {
                    frames,
                    follows,
                    speed: if speed.is_finite() { speed.clamp(1.0, 40.0) } else { 9.0 },
                    sleep_after,
                    idle_ticks: 0,
                    step: 0,
                    facing_left: false,
                    side: -1.0,
                    last_leader_x: None,
                };
                // Its element starts at 48, 48, so its middle is at 64, 64
                Some(Self { number, id, kind: Kind::Pixel(Box::new(pixel)), x: 64.0, y: 64.0, sprite: Sprite::Frame(2, false), window: None, drawn: None })
            }
            Spec::Oneko {} => Some(Self {
                number,
                id: CAT_ID.into(),
                kind: Kind::Cat(Cat::default()),
                x: 32.0,
                y: 32.0,
                sprite: Sprite::Cell(-3, -3),
                window: None,
                drawn: None,
            }),
        }
    }

    /// The cat only shows once its sheet is in
    fn present(&self) -> bool {
        !matches!(self.kind, Kind::Cat(_)) || matches!(SHEET.get(), Some(Some(_)))
    }
}

/// The page: Discord's client area in page pixels, where the pointer is in it, and its scale
struct Page {
    width: f64,
    height: f64,
    scale: f64,
    origin: POINT,
}

struct Random(u64);

impl Random {
    /// A number in 0..1
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn run(commands: Receiver<Command>) {
    register_class();
    let mut pets: Vec<Pet> = Vec::new();
    // Where the pointer was last seen over Discord, in page pixels
    let mut mouse: Option<(f64, f64)> = None;
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x9e37_79b9, |since| since.as_nanos() as u64) | 1;
    let mut random = Random(seed);
    let mut next_tick = Instant::now();
    loop {
        let mut message = MSG::default();
        // SAFETY: this thread's own queue, read into a local. Its messages go to the pet windows this thread made.
        unsafe {
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        // With no pet, wait for one without ticking
        let command = if pets.is_empty() {
            match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            }
        } else {
            match commands.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
                Ok(command) => Some(command),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        match command {
            Some(Command::Add { number, spec }) => {
                if let Some(pet) = Pet::new(number, spec) {
                    pets.push(pet);
                    // The cat moves first, so the others follow where it is now
                    pets.sort_by_key(|pet| !matches!(pet.kind, Kind::Cat(_)));
                }
                continue;
            }
            Some(Command::Remove { number }) => {
                pets.retain(|pet| pet.number != number);
                continue;
            }
            None => {}
        }
        next_tick = Instant::now() + TICK;
        let page = page();
        let Some(page) = page else {
            for pet in &mut pets {
                pet.hide();
            }
            continue;
        };
        if let Some(pointer) = pointer(&page) {
            mouse = Some(pointer);
        }
        for index in 0..pets.len() {
            if !pets[index].present() {
                pets[index].hide();
                continue;
            }
            let leader = leader_of(&pets, index);
            let pet = &mut pets[index];
            match &mut pet.kind {
                Kind::Pixel(pixel) => {
                    let (mx, my) = mouse.unwrap_or((64.0, 64.0));
                    let (leader_x, leader_y) = leader.unwrap_or((mx, my));
                    pet.sprite = pixel.tick(&mut pet.x, &mut pet.y, leader_x, leader_y, &page);
                }
                Kind::Cat(cat) => {
                    let (mx, my) = mouse.unwrap_or((0.0, 0.0));
                    if let Some(sprite) = cat.tick(&mut pet.x, &mut pet.y, mx, my, &page, &mut random) {
                        pet.sprite = sprite;
                    }
                }
            }
        }
        let insert_after = above_discord(&pets);
        for pet in &mut pets {
            if pet.present() {
                pet.draw(&page, insert_after);
            }
        }
    }
}

/// Where the pet `index` follows: the first pet it names that is showing
fn leader_of(pets: &[Pet], index: usize) -> Option<(f64, f64)> {
    let Kind::Pixel(pixel) = &pets[index].kind else { return None };
    pixel.follows.iter().find_map(|id| pets.iter().find(|pet| &pet.id == id && pet.present()).map(|pet| (pet.x, pet.y)))
}

impl PixelPet {
    /// Heads for a spot beside the leader on the side it came from, sits there and falls asleep after a while
    fn tick(&mut self, x: &mut f64, y: &mut f64, leader_x: f64, leader_y: f64, page: &Page) -> Sprite {
        if let Some(last) = self.last_leader_x
            && (leader_x - last).abs() > 2.0
        {
            self.side = if leader_x > last { -1.0 } else { 1.0 };
        }
        self.last_leader_x = Some(leader_x);
        let half = SIZE_PX / 2.0;
        if leader_x + self.side * BESIDE < half {
            self.side = 1.0;
        } else if leader_x + self.side * BESIDE > page.width - half {
            self.side = -1.0;
        }
        let spot_x = (leader_x + self.side * BESIDE).max(half).min(page.width - half);
        let spot_y = (leader_y + 4.0).max(half).min(page.height - half);
        let (dx, dy) = (spot_x - *x, spot_y - *y);
        let distance = dx.hypot(dy);
        self.step += 1;
        if distance < KEEP {
            self.idle_ticks += 1;
            self.facing_left = self.side > 0.0;
            if self.idle_ticks < self.sleep_after {
                return Sprite::Frame(2, self.facing_left);
            }
            return Sprite::Frame(if (self.step / 6) % 2 == 1 { 4 } else { 3 }, self.facing_left);
        }
        self.idle_ticks = 0;
        if dx.abs() > 2.0 {
            self.facing_left = dx < 0.0;
        }
        let step = self.speed.min(distance);
        *x += dx / distance * step;
        *y += dy / distance * step;
        Sprite::Frame(if self.step % 2 == 1 { 1 } else { 0 }, self.facing_left)
    }
}

/// oneko.js's sprite sets: the cells of each animation
fn sprite_set(name: &str) -> &'static [(i32, i32)] {
    match name {
        "idle" => &[(-3, -3)],
        "alert" => &[(-7, -3)],
        "scratchSelf" => &[(-5, 0), (-6, 0), (-7, 0)],
        "scratchWallN" => &[(0, 0), (0, -1)],
        "scratchWallS" => &[(-7, -1), (-6, -2)],
        "scratchWallE" => &[(-2, -2), (-2, -3)],
        "scratchWallW" => &[(-4, 0), (-4, -1)],
        "tired" => &[(-3, -2)],
        "sleeping" => &[(-2, 0), (-2, -1)],
        "N" => &[(-1, -2), (-1, -3)],
        "NE" => &[(0, -2), (0, -3)],
        "E" => &[(-3, 0), (-3, -1)],
        "SE" => &[(-5, -1), (-5, -2)],
        "S" => &[(-6, -3), (-7, -2)],
        "SW" => &[(-5, -3), (-6, -1)],
        "W" => &[(-4, -2), (-4, -3)],
        "NW" => &[(-1, 0), (-1, -1)],
        _ => &[(-3, -3)],
    }
}

fn cell(name: &str, frame: u64) -> Sprite {
    let set = sprite_set(name);
    let (x, y) = set[(frame % set.len() as u64) as usize];
    Sprite::Cell(x, y)
}

impl Cat {
    /// One frame of oneko.js. None keeps the sprite it shows.
    fn tick(&mut self, x: &mut f64, y: &mut f64, mouse_x: f64, mouse_y: f64, page: &Page, random: &mut Random) -> Option<Sprite> {
        self.frame_count += 1;
        let (dx, dy) = (*x - mouse_x, *y - mouse_y);
        let distance = dx.hypot(dy);
        if distance < CAT_SPEED || distance < 48.0 {
            return self.idle(*x, *y, page, random);
        }
        self.idle_animation = None;
        self.idle_animation_frame = 0;
        if self.idle_time > 1 {
            // Counts down after being alerted before it moves
            self.idle_time = self.idle_time.min(7) - 1;
            return Some(cell("alert", 0));
        }
        let mut direction = String::new();
        if dy / distance > 0.5 {
            direction.push('N');
        }
        if dy / distance < -0.5 {
            direction.push('S');
        }
        if dx / distance > 0.5 {
            direction.push('W');
        }
        if dx / distance < -0.5 {
            direction.push('E');
        }
        let sprite = cell(&direction, self.frame_count);
        *x -= dx / distance * CAT_SPEED;
        *y -= dy / distance * CAT_SPEED;
        *x = x.max(16.0).min(page.width - 16.0);
        *y = y.max(16.0).min(page.height - 16.0);
        Some(sprite)
    }

    fn idle(&mut self, x: f64, y: f64, page: &Page, random: &mut Random) -> Option<Sprite> {
        self.idle_time += 1;
        // Every twenty seconds or so
        if self.idle_time > 10 && (random.next() * 200.0).floor() == 0.0 && self.idle_animation.is_none() {
            let mut available = vec!["sleeping", "scratchSelf"];
            if x < 32.0 {
                available.push("scratchWallW");
            }
            if y < 32.0 {
                available.push("scratchWallN");
            }
            if x > page.width - 32.0 {
                available.push("scratchWallE");
            }
            if y > page.height - 32.0 {
                available.push("scratchWallS");
            }
            self.idle_animation = Some(available[((random.next() * available.len() as f64).floor() as usize).min(available.len() - 1)]);
        }
        let sprite = match self.idle_animation {
            Some("sleeping") => {
                if self.idle_animation_frame < 8 {
                    cell("tired", 0)
                } else {
                    let sprite = cell("sleeping", self.idle_animation_frame / 4);
                    if self.idle_animation_frame > 192 {
                        self.idle_animation = None;
                        self.idle_animation_frame = 0;
                    }
                    sprite
                }
            }
            Some(animation) => {
                let sprite = cell(animation, self.idle_animation_frame);
                if self.idle_animation_frame > 9 {
                    self.idle_animation = None;
                    self.idle_animation_frame = 0;
                }
                sprite
            }
            None => return Some(cell("idle", 0)),
        };
        self.idle_animation_frame += 1;
        Some(sprite)
    }
}

/// Discord's client area as the page, while it shows
fn page() -> Option<Page> {
    let window = crate::window::main_window()?;
    let mut rect = RECT::default();
    let mut origin = POINT { x: 0, y: 0 };
    // SAFETY: queries on a window handle, which fail cleanly if the window has gone. They write only our locals.
    let dpi = unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 || GetClientRect(window, &mut rect) == 0 {
            return None;
        }
        ClientToScreen(window, &mut origin);
        GetDpiForWindow(window)
    };
    let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
    let (width, height) = (f64::from(rect.right - rect.left) / scale, f64::from(rect.bottom - rect.top) / scale);
    (width > SIZE_PX && height > SIZE_PX).then_some(Page { width, height, scale, origin })
}

/// Where the pointer is on the page, while it is over Discord's window
fn pointer(page: &Page) -> Option<(f64, f64)> {
    let window = crate::window::main_window()?;
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos writes only `cursor`. The lookups take a point and handles, and a stale handle just fails.
    unsafe {
        if GetCursorPos(&mut cursor) == 0 {
            return None;
        }
        let under = WindowFromPoint(cursor);
        if under.is_null() || GetAncestor(under, GA_ROOT) != window {
            return None;
        }
    }
    let (x, y) = (f64::from(cursor.x - page.origin.x) / page.scale, f64::from(cursor.y - page.origin.y) / page.scale);
    (x >= 0.0 && y >= 0.0 && x < page.width && y < page.height).then_some((x, y))
}

/// The first non-pet window above Discord's, which pets go under, else `HWND_TOP`
fn above_discord(pets: &[Pet]) -> HWND {
    let Some(discord) = crate::window::main_window() else { return HWND_TOP };
    let ours: Vec<HWND> = pets.iter().filter_map(|pet| pet.window.as_ref().map(|canvas| canvas.window)).collect();
    // SAFETY: only walks the z-order. A stale handle or the top of it gives null.
    let above = |window: HWND| unsafe { GetWindow(window, GW_HWNDPREV) };
    let mut at = above(discord);
    while !at.is_null() && ours.contains(&at) {
        at = above(at);
    }
    if at.is_null() { HWND_TOP } else { at }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

const CLASS: &str = "EndcordPet";

fn register_class() {
    let class = wide(CLASS);
    let definition = WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        // SAFETY: null asks for the exe's own module, which stays loaded.
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszClassName: class.as_ptr(),
        ..Default::default()
    };
    // SAFETY: `definition` and the name it points at are alive for the call, and Windows copies both.
    unsafe { RegisterClassW(&definition) };
}

/// A pet's window and the bitmap it is drawn from. The raw pointers keep it on the pets thread that made the window,
/// which is the only thread DestroyWindow works from.
struct Canvas {
    window: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    old: *mut core::ffi::c_void,
    bits: *mut u8,
    size: i32,
    shown: bool,
}

impl Canvas {
    fn new(size: i32) -> Option<Self> {
        let class = wide(CLASS);
        // SAFETY: `class` is a live NUL-terminated name and the rest are values or null. Failure gives null, checked below.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                size,
                size,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return None;
        }
        // SAFETY: a new memory DC like the screen's. It takes no pointers.
        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                // Top-down rows
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `info` is a complete header for a size x size 32-bit DIB, and `bits` is a local that receives its pixels.
        let bitmap = unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0) };
        if bitmap.is_null() || bits.is_null() {
            // SAFETY: both were made above on this thread and nothing else has them.
            unsafe {
                DeleteDC(dc);
                DestroyWindow(window);
            }
            return None;
        }
        // SAFETY: puts our new bitmap in our new DC. The object it replaces is kept and put back in drop.
        let old = unsafe { SelectObject(dc, bitmap) };
        Some(Self { window, dc, bitmap, old, bits: bits as *mut u8, size, shown: false })
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the canvas owns these and drops once, on the thread that made the window (see the type).
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
            DestroyWindow(self.window);
        }
    }
}

impl Pet {
    fn hide(&mut self) {
        if let Some(canvas) = &mut self.window
            && canvas.shown
        {
            // SAFETY: our own window, from the thread that made it.
            unsafe { ShowWindow(canvas.window, SW_HIDE) };
            canvas.shown = false;
            self.drawn = None;
        }
    }

    /// Moves and redraws the pet just under `insert_after`
    fn draw(&mut self, page: &Page, insert_after: HWND) {
        let size = (SIZE_PX * page.scale).round().max(8.0) as i32;
        if self.window.as_ref().is_none_or(|canvas| canvas.size != size) {
            self.window = Canvas::new(size);
            self.drawn = None;
        }
        let Some(canvas) = &mut self.window else { return };
        let left = page.origin.x + ((self.x - SIZE_PX / 2.0) * page.scale).round() as i32;
        let top = page.origin.y + ((self.y - SIZE_PX / 2.0) * page.scale).round() as i32;
        if self.drawn != Some((self.sprite, left, top, size)) {
            if self.drawn.is_none_or(|(sprite, ..)| sprite != self.sprite) {
                paint(canvas, &self.kind, self.sprite);
            }
            let position = POINT { x: left, y: top };
            let extent = SIZE { cx: size, cy: size };
            let source = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            // SAFETY: the screen DC is released right after, and the rest are locals or our own window and DC.
            unsafe {
                let screen = GetDC(std::ptr::null_mut());
                UpdateLayeredWindow(canvas.window, screen, &position, &extent, canvas.dc, &source, 0, &blend, ULW_ALPHA);
                ReleaseDC(std::ptr::null_mut(), screen);
            }
            self.drawn = Some((self.sprite, left, top, size));
        }
        if !canvas.shown {
            // SAFETY: our own window, from the thread that made it.
            unsafe { ShowWindow(canvas.window, SW_SHOWNOACTIVATE) };
            canvas.shown = true;
        }
        // SAFETY: moves only our window in the z-order. A stale `insert_after` makes the call fail, nothing more.
        unsafe { SetWindowPos(canvas.window, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

/// Nearest-neighbour scaling, with colours premultiplied as layered windows need
fn paint(canvas: &mut Canvas, kind: &Kind, sprite: Sprite) {
    let size = canvas.size as usize;
    // SAFETY: `bits` is the canvas's own DIB, size x size 32-bit pixels, alive while the canvas is, and `&mut` keeps it ours.
    let pixels = unsafe { std::slice::from_raw_parts_mut(canvas.bits, size * size * 4) };
    for dy in 0..size {
        for dx in 0..size {
            let [r, g, b, a] = match (kind, sprite) {
                (Kind::Pixel(pixel), Sprite::Frame(frame, mirrored)) => {
                    let (mut sx, sy) = (dx * 16 / size, dy * 16 / size);
                    if mirrored {
                        sx = 15 - sx;
                    }
                    pixel.frames.get(frame).map_or([0; 4], |frame| frame[sy * 16 + sx])
                }
                (Kind::Cat(_), Sprite::Cell(cx, cy)) => match SHEET.get() {
                    Some(Some(sheet)) => {
                        let (x, y) = ((-cx) as usize * 32 + dx * 32 / size, (-cy) as usize * 32 + dy * 32 / size);
                        sheet.at(x, y)
                    }
                    _ => [0; 4],
                },
                _ => [0; 4],
            };
            let premultiply = |channel: u8| (u16::from(channel) * u16::from(a) / 255) as u8;
            let at = (dy * size + dx) * 4;
            pixels[at..at + 4].copy_from_slice(&[premultiply(b), premultiply(g), premultiply(r), a]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        Page { width: 800.0, height: 600.0, scale: 1.0, origin: POINT { x: 0, y: 0 } }
    }

    fn panda() -> Pet {
        let row = "kkkkkkkkkkkkkkkk".to_owned();
        let frames: HashMap<String, Vec<String>> = FRAME_NAMES.iter().map(|name| (name.to_string(), vec![row.clone(); 16])).collect();
        let spec = Spec::Pixel {
            id: "ec-oneko-panda".into(),
            palette: HashMap::from([("k".into(), "#262b38".into())]),
            frames,
            follows: vec!["oneko".into()],
            speed: 9.0,
            sleep_after: 3,
        };
        Pet::new(1, spec).unwrap()
    }

    #[test]
    fn a_pixel_pet_trots_to_its_leader_sits_and_falls_asleep() {
        let mut pet = panda();
        let Kind::Pixel(pixel) = &mut pet.kind else { panic!() };
        let (mut x, mut y) = (64.0, 64.0);
        let mut sprites = Vec::new();
        for _ in 0..80 {
            sprites.push(pixel.tick(&mut x, &mut y, 400.0, 300.0, &page()));
        }
        assert!(matches!(sprites[0], Sprite::Frame(0 | 1, false)), "runs right, facing right");
        assert!((x - 366.0).abs() < KEEP && (y - 304.0).abs() < KEEP, "beside its leader, on the side it came from: {x} {y}");
        assert!(sprites.iter().any(|sprite| matches!(sprite, Sprite::Frame(2, _))), "sits once there");
        assert!(matches!(sprites.last(), Some(Sprite::Frame(3 | 4, _))), "then sleeps");
    }

    #[test]
    fn the_cat_is_alerted_then_runs_in_eight_directions_and_stays_in_the_page() {
        let mut cat = Cat { idle_time: 5, ..Cat::default() };
        let mut random = Random(7);
        let (mut x, mut y) = (100.0, 100.0);
        let first = cat.tick(&mut x, &mut y, 400.0, 100.0, &page(), &mut random);
        assert_eq!(first, Some(cell("alert", 0)), "alerted before it runs");
        let mut sprite = first;
        for _ in 0..10 {
            sprite = cat.tick(&mut x, &mut y, 400.0, 100.0, &page(), &mut random);
        }
        assert!(matches!(sprite, Some(Sprite::Cell(-3, 0 | -1))), "runs east: {}", x);
        for _ in 0..200 {
            cat.tick(&mut x, &mut y, 2000.0, -500.0, &page(), &mut random);
        }
        assert!(x <= 800.0 - 16.0 && y >= 16.0, "kept in the page: {x} {y}");
    }

    #[test]
    fn colours_read_as_css_writes_them() {
        assert_eq!(color("#9ccbff"), Some([0x9c, 0xcb, 0xff, 255]));
        assert_eq!(color("nope"), None);
    }
}
