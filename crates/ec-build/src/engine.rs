//! Cliente del proceso del motor de PoB2 (contracts/engine.md) y un motor falso para los tests.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::{Value, json};

use crate::{Audit, Character, GemGroup, Stats};

pub const BOOT_TIMEOUT: Duration = Duration::from_secs(15);
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Variantes como mucho por petición `try_mods`.
pub const MAX_VARIANTS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// No hay PoB2 o su carpeta no es válida.
    NotInstalled(String),
    /// El motor no arrancó (mensaje del propio motor).
    Boot(String),
    /// PoB2 respondió con un error (build ilegible, slot inexistente…).
    Pob(String),
    Timeout,
    /// El proceso terminó o respondió algo que no es JSON.
    Crashed(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled(m) => write!(f, "Path of Building 2 no encontrado: {m}"),
            Self::Boot(m) => write!(f, "el motor de PoB2 no arrancó: {m}"),
            Self::Pob(m) => write!(f, "PoB2: {m}"),
            Self::Timeout => f.write_str("el motor de PoB2 tardó demasiado"),
            Self::Crashed(m) => write!(f, "el motor de PoB2 se cerró: {m}"),
        }
    }
}

/// Una petición JSON y su respuesta. Las funciones de abajo dan la API con tipos.
pub trait Engine {
    fn request(&mut self, req: &Value, timeout: Duration) -> Result<Value, EngineError>;
}

fn ok(v: Value) -> Result<Value, EngineError> {
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(v)
    } else {
        let msg = v
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("error desconocido");
        Err(EngineError::Pob(msg.to_owned()))
    }
}

pub fn load(e: &mut dyn Engine, xml: &str) -> Result<Stats, EngineError> {
    load_with(e, xml, &LoadOptions::default())
}

/// Qué se pide al cargar una build, además del XML.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadOptions {
    /// Skill principal (nombre de una skill activa), si la lleva.
    pub main: Option<String>,
    /// Opciones de la configuración de PoB2 (var → valor; en las casillas, distinto de 0 = marcada).
    pub config: std::collections::BTreeMap<String, f64>,
}

/// Carga la build con su skill principal y sus situaciones de combate.
pub fn load_with(e: &mut dyn Engine, xml: &str, opts: &LoadOptions) -> Result<Stats, EngineError> {
    let v = ok(e.request(
        &json!({"op": "load", "xml": xml, "main": opts.main.as_deref().unwrap_or(""), "config": opts.config}),
        LOAD_TIMEOUT,
    )?)?;
    Ok(Stats::from_json(v.get("stats").unwrap_or(&Value::Null)))
}

/// Una situación de combate de la configuración de PoB2 que importa a la build cargada.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatOption {
    pub var: String,
    pub label: String,
    /// Casilla (sí/no) o número (Rage, enemigos matados…).
    pub check: bool,
    pub value: f64,
    /// Tope (la Rage máxima de la build), si lo hay.
    pub max: Option<f64>,
}

pub fn combat_options(e: &mut dyn Engine) -> Result<Vec<CombatOption>, EngineError> {
    let v = ok(e.request(&json!({"op": "combat_options"}), CALL_TIMEOUT)?)?;
    Ok(v.get("options").and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .map(|o| CombatOption {
                var: o.get("var").and_then(Value::as_str).unwrap_or("").to_owned(),
                label: o.get("label").and_then(Value::as_str).unwrap_or("").to_owned(),
                check: o.get("check").and_then(Value::as_bool).unwrap_or(true),
                value: o.get("value").and_then(Value::as_f64).unwrap_or(0.0),
                max: o.get("max").and_then(Value::as_f64),
            })
            .collect()
    }))
}

pub fn character(e: &mut dyn Engine) -> Result<Character, EngineError> {
    Ok(Character::from_json(&ok(
        e.request(&json!({"op": "character"}), CALL_TIMEOUT)?
    )?))
}

pub fn set_active(
    e: &mut dyn Engine,
    items: Option<i64>,
    skills: Option<i64>,
    tree: Option<i64>,
) -> Result<Stats, EngineError> {
    let v = ok(e.request(
        &json!({"op": "set_active", "items": items, "skills": skills, "tree": tree}),
        LOAD_TIMEOUT,
    )?)?;
    Ok(Stats::from_json(v.get("stats").unwrap_or(&Value::Null)))
}

pub fn audit(e: &mut dyn Engine) -> Result<Audit, EngineError> {
    Ok(Audit::from_json(&ok(
        e.request(&json!({"op": "audit"}), CALL_TIMEOUT)?
    )?))
}

pub fn gems(e: &mut dyn Engine) -> Result<Vec<GemGroup>, EngineError> {
    Ok(GemGroup::list_from_json(&ok(
        e.request(&json!({"op": "gems"}), CALL_TIMEOUT)?
    )?))
}

/// Estadísticas de la build con el item de `slot` rehecho con cada lista de líneas (en orden).
/// `None` en una variante que PoB2 no pudo calcular. Parte las listas largas en lotes.
pub fn try_mods(
    e: &mut dyn Engine,
    slot: &str,
    variants: &[Vec<String>],
) -> Result<Vec<Option<Stats>>, EngineError> {
    let mut out = Vec::with_capacity(variants.len());
    for chunk in variants.chunks(MAX_VARIANTS) {
        let v = ok(e.request(
            &json!({"op": "try_mods", "slot": slot, "variants": chunk}),
            CALL_TIMEOUT,
        )?)?;
        let results = v
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for i in 0..chunk.len() {
            out.push(results.get(i).filter(|r| r.is_object()).map(Stats::from_json));
        }
    }
    Ok(out)
}

/// Volcado de la guía cargada (fase 4b).
pub fn guide_dump(e: &mut dyn Engine) -> Result<crate::guide_pob::GuideDump, EngineError> {
    let v = ok(e.request(&json!({"op": "guide_dump"}), LOAD_TIMEOUT)?)?;
    Ok(crate::guide_pob::GuideDump::from_json(&v))
}

/// Etapas (árbol y gemas) de guías `.build`, importadas por PoB2 sobre la build cargada, que queda
/// cambiada: el cliente debe volver a cargarla.
pub fn planner_dump(
    e: &mut dyn Engine,
    files: &[(String, String)],
) -> Result<crate::guide_pob::GuideDump, EngineError> {
    let fs: Vec<Value> = files
        .iter()
        .map(|(t, x)| json!({"title": t, "text": x}))
        .collect();
    let v = ok(e.request(&json!({"op": "planner_dump", "files": fs}), LOAD_TIMEOUT)?)?;
    for p in crate::strings(v.get("problems").unwrap_or(&Value::Null)) {
        tracing::warn!(%p, "guía .build");
    }
    Ok(crate::guide_pob::GuideDump::from_json(&v))
}

/// Un objeto (texto copiado del juego o de PoB2) probado en cada slot que lo acepta (`poa_compare`).
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub item: String,
    pub dps_stat: String,
    pub base: Stats,
    /// (slot, objeto equipado, estadísticas con el objeto nuevo).
    pub slots: Vec<(String, Option<String>, Stats)>,
}

/// Compara un objeto con lo equipado. `None` si PoB2 no lo entiende o no cabe en ningún slot.
pub fn compare(e: &mut dyn Engine, item: &str) -> Result<Option<Comparison>, EngineError> {
    let v = e.request(&json!({"op": "compare", "item": item}), CALL_TIMEOUT)?;
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Ok(None);
    }
    let slots: Vec<(String, Option<String>, Stats)> =
        v.get("slots").and_then(Value::as_array).map_or_default(|a| {
            a.iter()
                .map(|s| {
                    (
                        s.get("slot").and_then(Value::as_str).unwrap_or("").to_owned(),
                        s.get("equipped").and_then(Value::as_str).map(str::to_owned),
                        Stats::from_json(s.get("stats").unwrap_or(&Value::Null)),
                    )
                })
                .collect()
        });
    if slots.is_empty() {
        return Ok(None);
    }
    Ok(Some(Comparison {
        item: v.get("item").and_then(Value::as_str).unwrap_or("").to_owned(),
        dps_stat: v
            .get("dps_stat")
            .and_then(Value::as_str)
            .unwrap_or("CombinedDPS")
            .to_owned(),
        base: Stats::from_json(v.get("base").unwrap_or(&Value::Null)),
        slots,
    }))
}

/// Árbol activo y grupos de gemas (con ids) de la build cargada.
pub fn tree_nodes(
    e: &mut dyn Engine,
) -> Result<(crate::guide_pob::TreeSpec, Vec<crate::guide_pob::GroupDump>), EngineError> {
    let v = ok(e.request(&json!({"op": "tree_nodes"}), CALL_TIMEOUT)?)?;
    Ok((
        crate::guide_pob::tree_from_json(&v),
        crate::guide_pob::groups_from_json(v.get("groups").unwrap_or(&Value::Null)),
    ))
}

/// Puntos de pasiva disponibles a `level` y usados ahora.
pub fn points(e: &mut dyn Engine, level: u32) -> Result<(u32, u32), EngineError> {
    let v = ok(e.request(&json!({"op": "points", "level": level}), CALL_TIMEOUT)?)?;
    let n = |k: &str| {
        v.get(k).and_then(Value::as_f64).map_or(0, |x| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let u = x.max(0.0) as u32;
            u
        })
    };
    Ok((n("available"), n("used")))
}

/// La build con otro item en `slot`, sin cambiarla. `None` si PoB2 no puede llevarlo ahí.
pub fn try_item(e: &mut dyn Engine, slot: &str, item: &str) -> Result<Option<Stats>, EngineError> {
    let v = e.request(
        &json!({"op": "try_item", "slot": slot, "item": item}),
        CALL_TIMEOUT,
    )?;
    Ok(if v.get("ok").and_then(Value::as_bool) == Some(true) {
        v.get("stats").map(Stats::from_json)
    } else {
        None
    })
}

/// Variante de árbol: nodos que añadir `(id, modo)` y que quitar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeVariant {
    pub add: Vec<(u32, u8)>,
    pub remove: Vec<u32>,
}

/// Estadísticas base y de cada variante de árbol (`None` = PoB2 no la calcula: keystones, ascendencia…).
pub fn try_tree(
    e: &mut dyn Engine,
    variants: &[TreeVariant],
) -> Result<(Stats, Vec<Option<Stats>>), EngineError> {
    let mut out = Vec::with_capacity(variants.len());
    let mut base = Stats::default();
    for chunk in variants.chunks(300) {
        let vs: Vec<Value> = chunk
            .iter()
            .map(|v| json!({"add": v.add.iter().map(|(id, m)| json!({"id": id, "mode": m})).collect::<Vec<_>>(), "remove": v.remove}))
            .collect();
        let v = ok(e.request(
            &json!({"op": "try_tree", "variants": vs, "budget_ms": 8000}),
            LOAD_TIMEOUT,
        )?)?;
        base = Stats::from_json(v.get("base").unwrap_or(&Value::Null));
        let results = v
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for i in 0..chunk.len() {
            out.push(results.get(i).filter(|r| r.is_object()).map(Stats::from_json));
        }
    }
    Ok((base, out))
}

/// DPS de la skill del grupo `group` con cada variante de supports: `(posición, gemId o "" para quitar)`.
pub fn try_supports(
    e: &mut dyn Engine,
    group: u32,
    variants: &[Vec<(usize, String)>],
) -> Result<(Stats, Vec<Option<Stats>>), EngineError> {
    let vs: Vec<Value> = variants
        .iter()
        .map(|v| {
            Value::Array(
                v.iter()
                    .map(|(i, g)| {
                        if g.is_empty() {
                            json!({"index": i})
                        } else {
                            json!({"index": i, "gem": g})
                        }
                    })
                    .collect(),
            )
        })
        .collect();
    let v = ok(e.request(
        &json!({"op": "try_supports", "group": group, "variants": vs, "budget_ms": 8000}),
        LOAD_TIMEOUT,
    )?)?;
    let base = Stats::from_json(v.get("base").unwrap_or(&Value::Null));
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok((
        base,
        (0..variants.len())
            .map(|i| results.get(i).filter(|r| r.is_object()).map(Stats::from_json))
            .collect(),
    ))
}

/// Cambios de un loadout aplicados a la vez.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadoutChanges {
    pub items: std::collections::BTreeMap<String, String>,
    pub tree: Option<crate::guide_pob::TreeSpec>,
    /// Grupo → ids de los supports que debe tener.
    pub supports: std::collections::BTreeMap<u32, Vec<String>>,
}

/// Totales de la build con todos los cambios; la build queda como estaba (si no, `Crashed`).
pub fn loadout_stats(e: &mut dyn Engine, c: &LoadoutChanges) -> Result<Stats, EngineError> {
    let tree = c.tree.as_ref().map(|t| {
        json!({"nodes": t.nodes.iter().map(|(id, m)| json!({"id": id, "mode": m})).collect::<Vec<_>>(), "overrides": t.overrides})
    });
    let supports: serde_json::Map<String, Value> = c
        .supports
        .iter()
        .map(|(g, ids)| (g.to_string(), json!(ids)))
        .collect();
    let v = e.request(
        &json!({"op": "loadout_stats", "items": c.items, "tree": tree, "supports": supports}),
        LOAD_TIMEOUT,
    )?;
    if v.get("dirty").and_then(Value::as_bool) == Some(true) {
        return Err(EngineError::Crashed("la build no se pudo restaurar".to_owned()));
    }
    let v = ok(v)?;
    Ok(Stats::from_json(v.get("stats").unwrap_or(&Value::Null)))
}

/// El motor real: un proceso hijo del mismo exe con `--pob-worker <carpeta>`.
pub struct WorkerEngine {
    exe: PathBuf,
    pob_dir: PathBuf,
    child: Option<(Child, ChildStdin, Receiver<String>)>,
}

impl WorkerEngine {
    #[must_use]
    pub fn new(exe: PathBuf, pob_dir: PathBuf) -> Self {
        Self {
            exe,
            pob_dir,
            child: None,
        }
    }

    #[must_use]
    pub fn pob_dir(&self) -> &Path {
        &self.pob_dir
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    /// Identificador del proceso del motor, si está en marcha.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.0.id())
    }

    /// Cierra el proceso (la memoria vuelve entera al sistema).
    pub fn stop(&mut self) {
        if let Some((mut child, stdin, _)) = self.child.take() {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            tracing::info!("motor de PoB2 cerrado");
        }
    }

    fn start(&mut self) -> Result<(), EngineError> {
        let mut cmd = Command::new(&self.exe);
        cmd.arg(crate::worker_flag())
            .arg(&self.pob_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| EngineError::Boot(e.to_string()))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(EngineError::Boot("sin tuberías".to_owned()));
        };
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("pob2-reader".to_owned())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| EngineError::Boot(e.to_string()))?;
        let started = std::time::Instant::now();
        let Ok(first) = rx.recv_timeout(BOOT_TIMEOUT) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(EngineError::Boot("no respondió".to_owned()));
        };
        let v: Value = serde_json::from_str(&first).unwrap_or(Value::Null);
        if v.get("ready").and_then(Value::as_bool) != Some(true) {
            let _ = child.wait();
            let msg = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or(&first)
                .to_owned();
            return Err(EngineError::Boot(msg));
        }
        tracing::info!(ms = started.elapsed().as_millis(), dir = %self.pob_dir.display(), "motor de PoB2 listo");
        self.child = Some((child, stdin, rx));
        Ok(())
    }
}

impl Engine for WorkerEngine {
    fn request(&mut self, req: &Value, timeout: Duration) -> Result<Value, EngineError> {
        if self.child.is_none() {
            self.start()?;
        }
        let Some((_, stdin, rx)) = self.child.as_mut() else {
            return Err(EngineError::Crashed("sin proceso".to_owned()));
        };
        let line = format!("{req}\n");
        if stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            self.stop();
            return Err(EngineError::Crashed("no acepta peticiones".to_owned()));
        }
        match rx.recv_timeout(timeout) {
            Ok(reply) => serde_json::from_str::<Value>(&reply).map_err(|_| {
                self.stop();
                EngineError::Crashed("respuesta no JSON".to_owned())
            }),
            Err(RecvTimeoutError::Timeout) => {
                self.stop();
                Err(EngineError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.stop();
                Err(EngineError::Crashed("el proceso terminó".to_owned()))
            }
        }
    }
}

impl Drop for WorkerEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Motor falso: respuestas grabadas por operación y `try_mods` calculado por una función.
pub struct FakeEngine {
    pub replies: std::collections::BTreeMap<String, Value>,
    /// (slot, líneas de la variante) → estadísticas (`None` = PoB2 no pudo calcularla).
    #[allow(clippy::type_complexity)]
    pub try_mods: Box<dyn FnMut(&str, &[String]) -> Option<Value>>,
    pub calls: Vec<Value>,
}

impl FakeEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            replies: std::collections::BTreeMap::new(),
            try_mods: Box::new(|_, _| None),
            calls: Vec::new(),
        }
    }
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for FakeEngine {
    fn request(&mut self, req: &Value, _timeout: Duration) -> Result<Value, EngineError> {
        self.calls.push(req.clone());
        let op = req.get("op").and_then(Value::as_str).unwrap_or("");
        if op == "try_mods" {
            let slot = req.get("slot").and_then(Value::as_str).unwrap_or("");
            let variants: Vec<Vec<String>> = req
                .get("variants")
                .and_then(Value::as_array)
                .map_or_default(|a| a.iter().map(crate::strings).collect());
            let results: Vec<Value> = variants
                .iter()
                .map(|v| (self.try_mods)(slot, v).unwrap_or(Value::Null))
                .collect();
            return Ok(json!({"ok": true, "results": results}));
        }
        self.replies
            .get(op)
            .cloned()
            .ok_or_else(|| EngineError::Pob(format!("sin respuesta grabada para {op}")))
    }
}
