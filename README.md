<p align="center"><img src="crates/app/assets/logo.png" alt="Logo de exileCompanion" width="180"></p>

<h1 align="center">exileCompanion</h1>

**Una sola herramienta local y ligera para Path of Exile 2**, en lugar de tres. Reúne en un único `.exe` de unos 6 MB:
- price check de items y currency;
- valoración del alijo;
- precios de las recompensas de Ritual, Expedition y Breach;
- recomendaciones de mejora según tu build.

Funciona en tu PC, sin cuentas, sin anuncios y sin telemetría.

> **No afiliado ni respaldado por Grinding Gear Games.** Path of Exile es una marca de Grinding Gear Games.
> exileCompanion **no lee la memoria del juego, no modifica sus archivos y no envía pulsaciones al juego**.

| | |
|---|---|
| **Estado** | Fase 0 completada (base: overlay, atajos, liga automática y precios locales). El price check llega en la fase 1. |
| **Plataforma** | Windows 10/11 x64, con PoE2 en *ventana sin bordes* |
| **Consumo medido** | ~46 MB de RAM en reposo · 0 % de CPU en reposo · exe de 6,2 MB sin instalador ni runtimes |
| **Licencia** | MIT |

---

## ¿Por qué?

Para tener price check, valor del alijo, precios de mecánicas y consejos de build hoy hacen falta varias aplicaciones:
- alguna con anuncios o de pago;
- alguna que pide permisos de administrador;
- alguna que funciona leyendo la memoria del juego, con el riesgo de baneo que conlleva.

exileCompanion junta lo útil de todas ellas con tres reglas:
1. **Cumplir las normas de GGG.** Una acción por pulsación, sin lectura de memoria y solo APIs públicas.
2. **Local y privado.** Las únicas conexiones son poe.ninja, poe2scout y el CDN oficial de GGG (solo para los iconos).
3. **Mínimo consumo.** Rust nativo, sin navegador embebido. Con el juego cerrado no hace nada.

Se inspira en tres herramientas:
- POE Overlay II: price check y alijo.
- Divine Flow: precios en Ritual y Expedition.
- Path of Assistant: mejoras con Path of Building 2.

Lo que hacen lo reimplementa sin anuncios, sin cuentas y sin leer la memoria del juego.

## Inicio rápido (menos de 5 minutos)

Requisitos:
- [Rust](https://rustup.rs) 1.101 o posterior con la toolchain MSVC.
- *Visual Studio Build Tools* con el Windows SDK (lo usa `rc.exe` para el icono).

```powershell
git clone https://github.com/AndoniRueda/exileCompanion.git
cd exileCompanion
cargo build --release -p app
.\target\release\exile-companion.exe
```

1. Abre PoE2 en **Opciones → Gráficos → Ventana sin bordes**.
2. Vuelve al juego: arriba a la izquierda verás el panel del overlay con la liga y la antigüedad de los precios.
3. La primera vez que el juego está abierto, la app detecta la liga actual y descarga unos 680 precios en unos 15 s.

> El overlay no puede dibujarse sobre la **pantalla completa exclusiva**. Si la usas, la app te avisará.

## Uso

### Atajos

Solo actúan con PoE2 en primer plano. Fuera del juego, esas teclas llegan a la aplicación que estés usando.

| Atajo | Acción |
|---|---|
| `Alt+Shift+O` | Mostrar u ocultar el overlay |
| `Alt+Shift+W` | Abrir la ventana principal |
| `Alt+Shift+P` | Panel interactivo de prueba (acepta clics; `Esc` lo cierra y devuelve el foco al juego) |

Se cambian en la pestaña **Atajos**: *Cambiar*, pulsar la combinación y listo. La app avisa si eliges una combinación que ya usa otra acción o que pertenece al juego o al sistema (`Ctrl+C`, `Ctrl+Alt+C`, `Alt+F4`…).

### Ventana principal

| Pestaña | Qué hace |
|---|---|
| **Estado** | Estado de PoE2, del overlay y de los precios, y avisos (pantalla completa, HDR, liga terminada…) |
| **Precios** | Visor al estilo del Currency Exchange del juego: categorías a la izquierda, buscador y fichas de 4 en 4 con el icono oficial, el nombre y el precio. Las variantes de un objeto (Chaos Orb → Greater → Perfect) aparecen juntas y primero. Al pulsar una ficha se abre su detalle (valor en Exalted y Divine, gráfica de 7 días, categoría, fuente y antigüedad). Incluye currency, runas, omens, Breach, Expedition, Delirium, Abyss, esencias, soul cores, ídolos, gemas y Verisium |
| **Atajos** | Configuración de atajos |
| **Ajustes** | Liga, arranque con Windows y **posición del panel del overlay** (esquinas o ajuste fino, con vista previa sobre el juego) |

- En **Precios**, escribe para buscar; usa las flechas para moverte entre fichas, `Enter` para abrir o cerrar el detalle y `Esc` para cerrarlo.
- **⟳ Actualizar**, en la cabecera, descarga ligas y precios en el momento.
- Al **cerrar la ventana**, la app sigue activa junto al reloj. Para salir del todo: icono junto al reloj → **Salir**.

### Cuándo se conecta a Internet

| Momento | Qué descarga |
|---|---|
| Primer arranque, si no hay liga guardada | Lista de ligas |
| Al abrir PoE2 | Ligas y precios caducados |
| Cada 30 min **mientras el juego está abierto** | Precios |
| Al pulsar ⟳ Actualizar | Ligas y precios |
| Al ver en **Precios** fichas cuyo icono no está guardado | Ese icono, una sola vez (también con el juego cerrado, porque lo pides tú) |
| Con el juego cerrado | **Nada más** |

Si poe.ninja falla en una categoría, se usa poe2scout. Sin conexión, la app sigue mostrando los últimos precios guardados, marcados como *antiguo*.

### Opciones de línea de comandos

| Opción | Efecto |
|---|---|
| `--minimized` | Arranca oculta junto al reloj (es la que usa "Arrancar con Windows") |
| `--verbose` | Logs detallados |

## Configuración y datos

| Qué | Dónde |
|---|---|
| Configuración (atajos, liga, posición del overlay…) | `%APPDATA%\exileCompanion\config.toml` |
| Caché de precios e historial diario por liga | `%LOCALAPPDATA%\exileCompanion\cache.sqlite` |
| Iconos oficiales descargados (unos pocos MB) | `%LOCALAPPDATA%\exileCompanion\icons\` |
| Historial de ligas terminadas (si eliges *Archivar*) | `%LOCALAPPDATA%\exileCompanion\archive-<liga>.sqlite` |
| Logs (se guardan 7 días) | `%LOCALAPPDATA%\exileCompanion\logs\` |
| Arranque con Windows (opcional) | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\exileCompanion` |

Borrar la caché no afecta a la configuración. Ejemplo de `config.toml` (si un valor no es válido se usa el valor por defecto y se registra un aviso en el log):

```toml
league = "Conquerors of Wraeclast"   # si falta, se usa la liga vigente
reference_currency = "exalted"       # exalted | divine | chaos
refresh_minutes = 30                 # 10..=240
autostart = false

[hotkeys]                            # "" = sin asignar
"overlay.toggle" = "Alt+Shift+O"
"window.show" = "Alt+Shift+W"
"overlay.demo_panel" = "Alt+Shift+P"

[overlay.panels.status]              # posición relativa al juego (0–1)
x = 0.01
y = 0.02
visible = true
```

## Privacidad y normas de GGG

Lo que la app **no hace**:
- **No lee ni escribe la memoria del juego**, no inyecta código y no toca sus archivos. Para saber dónde está la ventana del juego usa solo eventos públicos de Windows.
- **No envía pulsaciones al juego.** Cada atajo produce como mucho una acción.

Lo que la app **sí hace**:
- **Conexiones salientes:** solo a `poe.ninja` y `api.poe2scout.com` (precios), y a `assets.poe.ninja` y `web.poecdn.com` (iconos de los objetos), con un User-Agent genérico (`exileCompanion/<versión>`). Respeta `Retry-After` y espera cada vez más entre reintentos cuando hay errores. Los iconos se descargan como mucho de 4 en 4, solo los que estás viendo, y se guardan en disco para no volver a pedirlos.
- **Telemetría:** ninguna. Los logs no guardan cuentas, cookies ni rutas de usuario.

Se comprueba en cada fase buscando en el código (`grep`) las llamadas prohibidas: `ReadProcessMemory`, `WriteProcessMemory`, `PROCESS_VM_READ`, `SendInput` y `keybd_event`.

## Hoja de ruta

| Fase | Contenido | Sustituye a | Estado |
|---|---|---|---|
| 0 · base | Ventana, overlay, atajos, liga automática, caché local de precios y visor de precios con iconos | — | ✅ |
| 1 · price check | Precio del item bajo el ratón con un atajo | POE Overlay II (checker) | ⏳ |
| 2 · alijo | Valor de las pestañas e historial de snapshots | POE Overlay II (alijo) | ⏳ |
| 3 · mecánicas | Precios de recompensas de Ritual, Expedition y Breach | Divine Flow | ⏳ |
| 4 · build | Mejoras por slot calculadas con Path of Building 2 | Path of Assistant | ⏳ |
| 5 · farmeo *(opcional)* | Mapas, tiempos y beneficio por hora | Divine Flow (HUD) | ⏳ |
| 6 · asistente *(opcional)* | Chat con un LLM limitado a herramientas de solo lectura | Path of Assistant (chat) | ⏳ |

**1 · Price check.** Un atajo copia el texto del item (una sola `Ctrl+C` por pulsación) y el overlay muestra su precio:
- **Currency y objetos intercambiables:** precio de la caché, con tendencia de 7 días.
- **Únicos y raros:** búsqueda en el trade oficial construida con los IDs oficiales de stats, con un rango de tiradas ajustable y un enlace para abrirla en el navegador. Respeta los límites de peticiones.

**2 · Alijo.**
- **Fuente:** tus pestañas públicas, consultadas en el trade por tu cuenta. Para las pestañas privadas, como complemento, copiando items con Ctrl+C.
- **Resultado:** valor por pestaña, los items más valiosos y la evolución entre snapshots guardados en local.

**3 · Mecánicas.**
- **Ritual y Expedition:** un atajo captura la ventana de recompensas (*Favours* de Ritual, *Runeshape* y vendedores de Expedition) y reconoce los items con el OCR nativo de Windows. Pinta el precio sobre cada recompensa y resalta la más valiosa; en Ritual, también el valor por Tribute. Hace una captura por pulsación y no lee memoria.
- **Breach:** precios de splinters, breachstones y catalysts en el price check y en un panel propio.

**4 · Build.**
- **Entrada:** importa tu build de Path of Building 2 (XML local o código) y valora cada slot de equipo y las gemas.
- **Para cada item:** los mods que deberías buscar, con DPS, EHP y resistencias antes y después calculados con el motor de PoB2. Incluye el consejo de "esperar al nivel N" y un enlace de búsqueda en el trade.
- **Opcional:** comparar con una guía de build (`.build` oficial o exportada de Mobalytics).

**5 · Farmeo.** Mapas y tiempos sacados de `Client.txt` (solo lectura) y beneficio calculado como diferencia entre snapshots del alijo, en Divine/hora.

**6 · Asistente.** Desactivado por defecto. Avisa antes de enviar datos fuera y nunca ejecuta comandos.

## Contribuir

```powershell
cargo test --workspace                                 # sin red: usa respuestas reales grabadas
cargo clippy --workspace --all-targets -- -D warnings  # 0 avisos (clippy pedantic)
cargo fmt --all --check
```

### Estructura

```
crates/
  ec-core    tipos comunes, bus de eventos, atajos, configuración, logging
  ec-win     integración con Windows (todo el código unsafe): seguimiento de PoE2, foco, una instancia, autoarranque, HDR/DPI
  ec-prices  ligas, fuentes (poe.ninja, poe2scout), control de peticiones, caché SQLite, hilo de refresco
  ec-icons   iconos oficiales: descarga bajo demanda, caché en disco, decodificación PNG/WebP
  app        binario exile-companion: ventana principal, overlay, panel, icono junto al reloj (egui/eframe + glow)
```

### Normas del proyecto

- **Cumplimiento de GGG:** las normas de GGG no se negocian.
- **Código unsafe:** solo en `ec-win`, y cada bloque con un comentario `// SAFETY:`.
- **Presupuesto de recursos:** como mucho 60 MB de RAM en reposo y un exe de como mucho 30 MB.
- **Dependencias:** pocas y maduras; cada una nueva debe justificarse.

### Probar sin PoE2

En builds de depuración, `EXILE_FAKE_GAME_TITLE="<título de una ventana>"` hace que cualquier ventana cuente como el juego. Sirve para probar el overlay y los atajos sin tener PoE2 abierto.

## Licencia

[MIT](LICENSE).
