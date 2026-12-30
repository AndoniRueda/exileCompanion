//! Acceso mínimo al `lua51.dll` (LuaJIT) de la instalación de Path of Building 2 del usuario
//! (spec 006 research R1, R3). Es la única zona `unsafe` del crate: ocho funciones de la API C
//! de Lua cargadas con `LoadLibraryExW`/`GetProcAddress`, como hace Path of Assistant con `ctypes`.

use std::ffi::{c_char, c_int, c_void};
use std::path::Path;

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW, SetDllDirectoryW,
};
use windows::core::{HSTRING, PCSTR};

type State = *mut c_void;
const LUA_GLOBALSINDEX: c_int = -10002;

#[allow(clippy::struct_field_names)]
struct Api {
    new_state: unsafe extern "C" fn() -> State,
    open_libs: unsafe extern "C" fn(State),
    load_buffer: unsafe extern "C" fn(State, *const c_char, usize, *const c_char) -> c_int,
    pcall: unsafe extern "C" fn(State, c_int, c_int, c_int) -> c_int,
    to_lstring: unsafe extern "C" fn(State, c_int, *mut usize) -> *const c_char,
    set_top: unsafe extern "C" fn(State, c_int),
    get_field: unsafe extern "C" fn(State, c_int, *const c_char),
    push_lstring: unsafe extern "C" fn(State, *const c_char, usize),
}

/// Un estado de Lua vivo. No es `Send`: se usa solo en el hilo principal del proceso del motor.
/// No se cierra el estado ni se descarga la DLL: el proceso del motor termina al acabar.
pub struct Lua {
    api: Api,
    state: State,
}

impl Lua {
    /// Carga `lua51.dll` de `pob_dir` y crea un estado con las librerías estándar.
    pub fn open(pob_dir: &Path) -> Result<Self, String> {
        let dll = pob_dir.join("lua51.dll");
        // SAFETY: cadenas HSTRING válidas durante la llamada. El directorio de DLLs se cambia
        // para que las dependencias de PoB2 (lua-utf8.dll…) se busquen en su carpeta.
        let module = unsafe {
            SetDllDirectoryW(&HSTRING::from(pob_dir.as_os_str()))
                .map_err(|e| format!("SetDllDirectory: {e}"))?;
            LoadLibraryExW(
                &HSTRING::from(dll.as_os_str()),
                None,
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
            .map_err(|e| format!("no se pudo cargar {}: {e}", dll.display()))?
        };
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: el módulo está cargado; el nombre termina en nulo.
                let f = unsafe { GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr())) };
                match f {
                    // SAFETY: transmutamos al prototipo documentado de la API C de Lua 5.1.
                    Some(f) => unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f) },
                    None => {
                        // SAFETY: el módulo se cargó arriba y no se usa más.
                        unsafe {
                            let _ = FreeLibrary(module);
                        }
                        return Err(format!("lua51.dll sin {}", $name));
                    }
                }
            }};
        }
        let api = Api {
            new_state: sym!("luaL_newstate", unsafe extern "C" fn() -> State),
            open_libs: sym!("luaL_openlibs", unsafe extern "C" fn(State)),
            load_buffer: sym!(
                "luaL_loadbuffer",
                unsafe extern "C" fn(State, *const c_char, usize, *const c_char) -> c_int
            ),
            pcall: sym!(
                "lua_pcall",
                unsafe extern "C" fn(State, c_int, c_int, c_int) -> c_int
            ),
            to_lstring: sym!(
                "lua_tolstring",
                unsafe extern "C" fn(State, c_int, *mut usize) -> *const c_char
            ),
            set_top: sym!("lua_settop", unsafe extern "C" fn(State, c_int)),
            get_field: sym!("lua_getfield", unsafe extern "C" fn(State, c_int, *const c_char)),
            push_lstring: sym!(
                "lua_pushlstring",
                unsafe extern "C" fn(State, *const c_char, usize)
            ),
        };
        // SAFETY: funciones recién resueltas de la DLL cargada.
        let state = unsafe { (api.new_state)() };
        if state.is_null() {
            return Err("luaL_newstate devolvió NULL".to_owned());
        }
        // SAFETY: estado válido recién creado.
        unsafe { (api.open_libs)(state) };
        Ok(Self { api, state })
    }

    /// Texto en la cima de la pila (el error) y limpia la pila.
    fn pop_string(&self) -> String {
        let mut len = 0usize;
        // SAFETY: estado válido; lua_tolstring devuelve NULL o un puntero a `len` bytes que vive
        // mientras el valor siga en la pila (lo copiamos antes de lua_settop).
        unsafe {
            let p = (self.api.to_lstring)(self.state, -1, &raw mut len);
            let out = if p.is_null() {
                String::new()
            } else {
                String::from_utf8_lossy(std::slice::from_raw_parts(p.cast::<u8>(), len)).into_owned()
            };
            (self.api.set_top)(self.state, 0);
            out
        }
    }

    /// Ejecuta un bloque de código Lua.
    pub fn run(&self, code: &str, name: &str) -> Result<(), String> {
        let chunk = format!("={name}\0");
        // SAFETY: `code` vive durante la llamada y se pasa con su longitud; `chunk` termina en nulo.
        unsafe {
            if (self.api.load_buffer)(
                self.state,
                code.as_ptr().cast(),
                code.len(),
                chunk.as_ptr().cast(),
            ) != 0
            {
                return Err(self.pop_string());
            }
            if (self.api.pcall)(self.state, 0, 0, 0) != 0 {
                return Err(self.pop_string());
            }
        }
        Ok(())
    }

    /// Llama a la función global `function` con un argumento de texto y devuelve su resultado.
    pub fn call(&self, function: &str, arg: &str) -> Result<String, String> {
        let name = format!("{function}\0");
        // SAFETY: estado válido; cadenas vivas durante la llamada.
        unsafe {
            (self.api.get_field)(self.state, LUA_GLOBALSINDEX, name.as_ptr().cast());
            (self.api.push_lstring)(self.state, arg.as_ptr().cast(), arg.len());
            if (self.api.pcall)(self.state, 1, 1, 0) != 0 {
                return Err(self.pop_string());
            }
        }
        Ok(self.pop_string())
    }
}

/// Ruta corta 8.3 (solo ASCII) para que LuaJIT, que abre archivos con la API ANSI, pueda usarla.
#[must_use]
pub fn short_ascii_path(path: &Path) -> Option<String> {
    let text = path.to_string_lossy();
    if text.is_ascii() {
        return Some(text.into_owned());
    }
    let wide = HSTRING::from(path.as_os_str());
    let mut buf = vec![0u16; 1024];
    // SAFETY: búfer de 1024 u16 propiedad de esta función.
    let n = unsafe { GetShortPathNameW(&wide, Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n]);
    s.is_ascii().then_some(s)
}
