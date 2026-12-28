//! Optional SDL2 controller driver. Call on the main event thread. No SDL2
//! install is required for keyboard and touch-only applications.
use libloading::Library;
use std::{collections::BTreeMap, ffi::c_void, marker::PhantomData, rc::Rc};
type Handle = *mut c_void;
const GAMECONTROLLER: u32 = 0x2000;
macro_rules! api{
 ($($name:ident($($t:ty),*) -> $ret:ty),*)=>{
 #[allow(non_snake_case)]
 struct Api{ $($name:unsafe extern "C" fn($($t),*)->$ret,)* _library:Library}
 impl Api{
 fn load(lib:Library)->Result<Self,libloading::Error>{
 // SAFETY: symbols are standard SDL2 ABI entry points. Keep the handle alive until all calls finish.
 unsafe{Ok(Self{$($name:*lib.get(concat!(stringify!($name),"\0").as_bytes())?,)*_library:lib})}
 }
 }
 }
}
api!(
 SDL_InitSubSystem(u32)->i32,SDL_QuitSubSystem(u32)->(),SDL_GameControllerUpdate()->(),
 SDL_NumJoysticks()->i32,SDL_JoystickGetDeviceInstanceID(i32)->i32,
 SDL_IsGameController(i32)->i32,SDL_GameControllerOpen(i32)->Handle,
 SDL_GameControllerGetAttached(Handle)->i32,SDL_GameControllerClose(Handle)->(),
 SDL_GameControllerGetAxis(Handle,i32)->i16,SDL_GameControllerGetButton(Handle,i32)->u8,
 SDL_GameControllerRumble(Handle,u16,u16,u32)->i32
);
pub struct Controllers {
    api: Api,
    pads: BTreeMap<i32, Handle>,
    _main: PhantomData<Rc<()>>,
}
#[derive(Clone, Copy, Debug)]
pub struct Pad {
    pub id: i32,
    pub axes: [f32; 6],
    pub buttons: [bool; 15],
}
impl Controllers {
    pub fn open() -> Option<Self> {
        let name = if cfg!(target_os = "windows") {
            "SDL2.dll"
        } else if cfg!(target_os = "macos") {
            "libSDL2-2.0.0.dylib"
        } else {
            "libSDL2-2.0.so.0"
        };
        // SAFETY: load the platform SDL2 library and balance subsystem ownership in Drop.
        let api = Api::load(unsafe { Library::new(name) }.ok()?).ok()?;
        if unsafe { (api.SDL_InitSubSystem)(GAMECONTROLLER) } != 0 {
            return None;
        }
        Some(Self {
            api,
            pads: BTreeMap::new(),
            _main: PhantomData,
        })
    }
    pub fn poll(&mut self) -> Vec<Pad> {
        let s = &self.api;
        // SAFETY: map contains only open, non-null handles owned by this object.
        // Drop detached handles before enumerating device indices, which can change.
        unsafe {
            (s.SDL_GameControllerUpdate)();
            self.pads.retain(|_, p| {
                if (s.SDL_GameControllerGetAttached)(*p) == 0 {
                    (s.SDL_GameControllerClose)(*p);
                    false
                } else {
                    true
                }
            });
            for i in 0..(s.SDL_NumJoysticks)() {
                if self.pads.len() >= 8 {
                    break;
                }
                let id = (s.SDL_JoystickGetDeviceInstanceID)(i);
                if id < 0 || self.pads.contains_key(&id) || (s.SDL_IsGameController)(i) == 0 {
                    continue;
                }
                let p = (s.SDL_GameControllerOpen)(i);
                if !p.is_null() {
                    self.pads.insert(id, p);
                }
            }
            self.pads
                .iter()
                .map(|(&id, &p)| Pad {
                    id,
                    axes: std::array::from_fn(|i| {
                        ((s.SDL_GameControllerGetAxis)(p, i as i32) as f32 / 32767.).clamp(-1., 1.)
                    }),
                    buttons: std::array::from_fn(|i| {
                        (s.SDL_GameControllerGetButton)(p, i as i32) != 0
                    }),
                })
                .collect()
        }
    }
    pub fn rumble(&mut self, id: i32, low: u16, high: u16, ms: u32) -> bool {
        // SAFETY: handles are removed from the map before closing.
        self.pads.get(&id).is_some_and(|p| unsafe {
            (self.api.SDL_GameControllerRumble)(*p, low, high, ms.min(5000)) == 0
        })
    }
}
impl Drop for Controllers {
    fn drop(&mut self) {
        // SAFETY: close each owned handle exactly once before releasing SDL2.
        unsafe {
            for &p in self.pads.values() {
                (self.api.SDL_GameControllerClose)(p)
            }
            (self.api.SDL_QuitSubSystem)(GAMECONTROLLER)
        }
    }
}
#[test]
fn virtual_hotplug() {
    let Some(mut c) = Controllers::open() else {
        eprintln!("SDL2 unavailable");
        return;
    };
    unsafe {
        let lib = &c.api._library;
        let attach = *lib
            .get::<unsafe extern "C" fn(i32, i32, i32, i32) -> i32>(b"SDL_JoystickAttachVirtual\0")
            .unwrap();
        let detach = *lib
            .get::<unsafe extern "C" fn(i32) -> i32>(b"SDL_JoystickDetachVirtual\0")
            .unwrap();
        let old = c.poll().len();
        let a = attach(1, 6, 15, 0);
        let b = attach(1, 6, 15, 0);
        assert!(a >= 0 && b >= 0);
        assert_eq!(c.poll().len(), (old + 2).min(8));
        assert_eq!(detach(b), 0);
        assert_eq!(detach(a), 0);
        assert_eq!(c.poll().len(), old);
    }
}
