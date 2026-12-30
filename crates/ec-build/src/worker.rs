//! Proceso del motor: `exile-companion.exe --pob-worker <carpeta de PoB2>` (contracts/engine.md).
//!
//! Carga el `lua51.dll` del PoB2 del usuario, ejecuta `headless.lua` de Path of Assistant (MIT) y
//! las funciones propias de `ec_headless.lua`, y responde una línea JSON por cada línea JSON que
//! llega por stdin. Termina cuando se cierra stdin (la app cerró la tubería o murió).

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::lua::{Lua, short_ascii_path};

const HEADLESS: &str = include_str!("../../../third_party/path_of_assistant/headless.lua");
const EC_HEADLESS: &str = include_str!("ec_headless.lua");
const GC: &str = "collectgarbage('collect')";

const FLAG: &str = crate::worker_flag();

/// Punto de entrada del proceso del motor. Devuelve el código de salida.
#[must_use]
pub fn run(args: &[String]) -> i32 {
    let mut out = std::io::stdout().lock();
    let Some(dir) = args.iter().position(|a| a == FLAG).and_then(|i| args.get(i + 1)) else {
        let _ = writeln!(
            out,
            "{}",
            json!({"ok": false, "ready": false, "error": "falta la carpeta de PoB2"})
        );
        return 2;
    };
    let lua = match boot(Path::new(dir)) {
        Ok(lua) => lua,
        Err(e) => {
            let _ = writeln!(out, "{}", json!({"ok": false, "ready": false, "error": cut(&e)}));
            return 1;
        }
    };
    // Lo que queda tras arrancar PoB2 (tablas temporales de la carga) se libera ya.
    let _ = lua.run(GC, "ec_gc");
    let _ = writeln!(out, "{}", json!({"ok": true, "ready": true}));
    let _ = out.flush();
    let mut since_gc = 0u32;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) => answer(&lua, &req),
            Err(e) => json!({"ok": false, "error": format!("petición inválida: {e}")}).to_string(),
        };
        // Una respuesta siempre ocupa una sola línea.
        let reply = reply.replace(['\n', '\r'], " ");
        if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
            break;
        }
        // Tras responder (no retrasa la respuesta): recolección completa tras cargar o valorar, y cada
        // pocos lotes de variantes; sin ella el montón de Lua crece ~100 MB con las propuestas.
        since_gc += 1;
        let heavy = line.contains("\"op\":\"load\"")
            || line.contains("\"op\":\"set_active\"")
            || line.contains("\"op\":\"audit\"")
            || line.contains("\"op\":\"loadout_stats\"")
            || line.contains("\"op\":\"guide_dump\"")
            || line.contains("\"op\":\"planner_dump\"");
        if heavy || since_gc >= 12 {
            let _ = lua.run(GC, "ec_gc");
            since_gc = 0;
        }
    }
    0
}

fn cut(s: &str) -> String {
    s.chars().take(500).collect()
}

fn user_dir() -> Option<String> {
    let dir = std::env::temp_dir().join("exileCompanion-pob2");
    std::fs::create_dir_all(&dir).ok()?;
    let s = short_ascii_path(&dir)?;
    Some(format!("{}/", s.replace('\\', "/")))
}

fn boot(dir: &Path) -> Result<Lua, String> {
    for f in ["lua51.dll", "Launch.lua", "Modules/Main.lua"] {
        if !dir.join(f).is_file() {
            return Err(format!(
                "{} no parece una instalación de PoB2 (falta {f})",
                dir.display()
            ));
        }
    }
    let dir: PathBuf = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    // PoB2 carga Data/, Modules/ y sus módulos C relativos a su carpeta: todas las rutas que ve
    // Lua son relativas a ella (sirve aunque el nombre de usuario no sea ASCII).
    std::env::set_current_dir(&dir).map_err(|e| format!("no se pudo entrar en {}: {e}", dir.display()))?;
    let lua = Lua::open(&dir)?;
    let user = user_dir().unwrap_or_default();
    lua.run(
        &format!(
            "package.path = \"lua/?.lua;lua/?/init.lua;runtime/lua/?.lua;runtime/lua/?/init.lua;\" .. package.path\n\
             package.cpath = \"./?.dll;\" .. package.cpath\n\
             POA_USER_PATH = [[{user}]]\n"
        ),
        "ec_prelude",
    )?;
    // Un solo bloque: ec_headless.lua usa los locales de headless.lua.
    let code = format!("{HEADLESS}\n{EC_HEADLESS}");
    lua.run(&code, "headless")?;
    Ok(lua)
}

fn answer(lua: &Lua, req: &Value) -> String {
    let op = req.get("op").and_then(Value::as_str).unwrap_or("");
    let text = |k: &str| req.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let call = match op {
        // Tras cargar: la skill pedida (`main`) o, si la principal no hace daño, la que más DPS da.
        "load" => lua.call("poa_load_build", &text("xml")).inspect(|r| {
            if r.contains("\"ok\":true") || r.contains("\"ok\": true") {
                if let Some(set) = req.get("config").filter(|c| c.is_object()) {
                    let _ = lua.call("ec_set_config", &serde_json::json!({"set": set}).to_string());
                }
                let main = serde_json::json!({"name": text("main")}).to_string();
                let _ = lua.call("ec_fix_main_skill", &main);
            }
        }),
        "character" => lua.call("ec_character", ""),
        "set_active" => lua.call(
            "ec_set_active",
            &json!({"items": req.get("items"), "skills": req.get("skills"), "tree": req.get("tree")})
                .to_string(),
        ),
        "audit" => lua.call("poa_audit", ""),
        "gems" => lua.call("ec_gems", ""),
        "try_mods" => lua.call(
            "poa_try_mods",
            &json!({"slot": text("slot"), "variants": req.get("variants").cloned().unwrap_or(json!([]))})
                .to_string(),
        ),
        // Fase 4b: la petición entera va como argumento (cada función lee lo suyo).
        "guide_dump" => lua.call("ec_guide_dump", ""),
        "tree_nodes" => lua.call("ec_tree_nodes", ""),
        "points" => lua.call("ec_points", &req.to_string()),
        "try_item" => lua.call("ec_try_item", &req.to_string()),
        "try_tree" => lua.call("poa_try_tree", &req.to_string()),
        "try_supports" => lua.call("poa_try_supports", &req.to_string()),
        "loadout_stats" => lua.call("ec_loadout_stats", &req.to_string()),
        "compare" => lua.call("poa_compare", &text("item")),
        "planner_dump" => lua.call("ec_planner_dump", &req.to_string()),
        // Fase 4d: tooltips de PoB2.
        "item_tooltips" => lua.call("ec_item_tooltips", &req.to_string()),
        "gem_tooltips" => lua.call("ec_gem_tooltips", &req.to_string()),
        "compare_tooltip" => lua.call("ec_compare_tooltip", &text("item")),
        "combat_options" => lua.call("ec_combat_options", ""),
        "gc" => lua.run(GC, "ec_gc").and_then(|()| lua.call("ec_heap", "")),
        _ => return json!({"ok": false, "error": format!("operación desconocida: {op}")}).to_string(),
    };
    match call {
        Ok(s) if s.trim_start().starts_with('{') => s,
        Ok(s) => json!({"ok": false, "error": cut(&format!("respuesta no JSON: {s}"))}).to_string(),
        Err(e) => json!({"ok": false, "error": cut(&e)}).to_string(),
    }
}
