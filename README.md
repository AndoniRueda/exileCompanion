<p align="center"><img src="crates/app/assets/logo.png" alt="Logo de exileCompanion" width="180"></p>

<h1 align="center">exileCompanion</h1>

**Una sola herramienta local y ligera para Path of Exile 2**, en lugar de tres. Reúne en un único `.exe` de unos 7 MB:
- price check de items y currency;
- valoración del alijo;
- precios de las recompensas de Ritual, Expedition y Breach;
- recomendaciones de mejora según tu build.

Funciona en tu PC, sin cuentas, sin anuncios y sin telemetría.

> **No afiliado ni respaldado por Grinding Gear Games.** Path of Exile es una marca de Grinding Gear Games.
> exileCompanion **no lee la memoria del juego ni modifica sus archivos**. La única tecla que envía al juego es **una** combinación de copia cuando pulsas el atajo de price check.

| | |
|---|---|
| **Estado** | Fases 0 (base y visor de precios), 1 (price check) y 2 (alijo) completadas. Siguiente: precios de mecánicas (Ritual, Expedition, Breach). |
| **Plataforma** | Windows 10/11 x64, con PoE2 en *ventana sin bordes* |
| **Consumo medido** | ~48 MB al arrancar y ~3 MB tras un minuto en reposo (la app devuelve a Windows la memoria que no usa) · 0 % de CPU en reposo · exe de 7,2 MB sin instalador ni runtimes |
| **Licencia** | MIT |

<table>
  <tr>
    <td align="center" width="34%"><img src="assets/screenshots/price-check.png" alt="Panel del price check junto al objeto: el anillo dibujado como en el juego, recuadros mín/máx por mod, valor estimado y los 10 anuncios más baratos"></td>
    <td align="center"><img src="assets/screenshots/price-viewer.png" alt="Pestaña Precios: categorías a la izquierda y fichas con el icono oficial y el precio, con las variantes Chaos, Greater y Perfect juntas"></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Price check</b> (<code>Alt+D</code>) de un raro: objeto como en el juego, filtros por mod, valor estimado y anuncios del trade. Las cuentas de los vendedores están pixeladas en la captura.</sub></td>
    <td align="center"><sub><b>Visor de precios</b>: unos 680 precios de currency, esencias, runas, Breach, Ritual… con los iconos oficiales.</sub></td>
  </tr>
</table>

---

## ¿Por qué?

Para tener price check, valor del alijo, precios de mecánicas y consejos de build hoy hacen falta varias aplicaciones:
- alguna con anuncios o de pago;
- alguna que pide permisos de administrador;
- alguna que funciona leyendo la memoria del juego, con el riesgo de baneo que conlleva.

exileCompanion junta lo útil de todas ellas con tres reglas:
1. **Cumplir las normas de GGG.** Una acción por pulsación, sin lectura de memoria y solo APIs públicas.
2. **Local y privado.** Las únicas conexiones son poe.ninja, poe2scout, el trade oficial de GGG (solo cuando lo pides) y su CDN (para los iconos).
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
4. Pon el ratón sobre cualquier objeto y pulsa **`Alt+D`**: verás su precio junto al cursor.

> El overlay no puede dibujarse sobre la **pantalla completa exclusiva**. Si la usas, la app te avisará.

## Uso

### Atajos

Solo actúan con PoE2 en primer plano. Fuera del juego, esas teclas llegan a la aplicación que estés usando.

| Atajo | Acción |
|---|---|
| `Alt+Shift+O` | Mostrar u ocultar el overlay |
| `Alt+Shift+W` | Abrir la ventana principal |
| `Alt+D` | **Price check** del objeto bajo el cursor |
| `Alt+Shift+S` | **Alijo** sobre el juego (`Esc` o el mismo atajo lo cierran) |
| `Alt+Shift+P` | Panel interactivo de prueba (acepta clics; `Esc` lo cierra y devuelve el foco al juego) |

Se cambian en la pestaña **Atajos**: *Cambiar*, pulsar la combinación y listo. La app avisa si eliges una combinación que ya usa otra acción o que pertenece al juego o al sistema (`Ctrl+C`, `Ctrl+Alt+C`, `Alt+F4`…).

### Ventana principal

| Pestaña | Qué hace |
|---|---|
| **Estado** | Estado de PoE2, del overlay y de los precios, y avisos (pantalla completa, HDR, liga terminada…) |
| **Precios** | Visor al estilo del Currency Exchange del juego: categorías a la izquierda, buscador y fichas de 4 en 4 con el icono oficial, el nombre y el precio. Las variantes de un objeto (Chaos Orb → Greater → Perfect) aparecen juntas y primero. Al pulsar una ficha se abre su detalle (valor en Exalted y Divine, gráfica de 7 días, categoría, fuente y antigüedad). Incluye currency, runas, omens, Breach, Expedition, Delirium, Abyss, esencias, soul cores, ídolos, gemas y Verisium |
| **Alijo** | Tus pestañas públicas dibujadas como en el juego, con el valor de cada objeto, el total y su evolución (ver [Alijo](#alijo)) |
| **Atajos** | Configuración de atajos |
| **Ajustes** | Liga, arranque con Windows, combinación de copia del price check y **posición del panel del overlay** (esquinas o ajuste fino, con vista previa sobre el juego) |

- En **Precios**, escribe para buscar; usa las flechas para moverte entre fichas, `Enter` para abrir o cerrar el detalle y `Esc` para cerrarlo.
- **Actualizar**, en la cabecera, descarga ligas y precios en el momento.
- Al **cerrar la ventana**, la app sigue activa junto al reloj. Para salir del todo: icono junto al reloj → **Salir**.

### Price check

Pon el ratón sobre un objeto del juego y pulsa `Alt+D`. Junto al cursor aparece un panel con su precio:
- **Currency y objetos intercambiables:** precio de la caché local (sin conexión), con el valor del montón, la tendencia de 7 días, la fuente y la antigüedad.
- **Únicos y raros:** búsqueda en el trade oficial, solo de anuncios disponibles (compra instantánea o vendedor en línea):
  - recuadro de **valor estimado** (valor, rango y fiabilidad), calculado con el grupo de anuncios más baratos de los 10 primeros tras descartar precios cebo. Se muestra en Exalted si no llega a 3 Chaos, en Chaos si no llega a 1 Divine, en Divine si no llega a 1 Mirror y, si no, en Mirror;
  - el objeto dibujado como en el juego, con el tier de cada mod y recuadros **mín/máx**; un clic en un mod lo activa o lo quita de la búsqueda;
  - los 10 anuncios más baratos con precio, nivel, calidad, cuenta y antigüedad; al pasar el ratón por un precio ves su equivalencia en Divine, Exalted y Chaos, y el ojo 👁 muestra el objeto anunciado completo;
  - modos **Base de crafteo** (la base, su nivel de objeto y sus mods fracturados), **Rápido** (−10 %), **Exacto** y **Amplio** (−20 %), y ajuste mod a mod; en los raros, las resistencias y la vida se suman en totales;
  - con menos de 3 anuncios, **Ampliar y reintentar** relaja la búsqueda un paso por clic (modo Amplio, después quita el mod menos valioso; los niveles de gemas se conservan hasta el final);
  - **tus tasaciones anteriores** de esa base (historial local de 90 días) aparecen bajo el valor estimado;
  - **Abrir en el trade** abre la misma búsqueda en el navegador.
- El panel se cierra con `Esc`, al alejar el ratón, al pulsar otra vez `Alt+D` o al cambiar de aplicación (Alt+Tab). Con una herramienta de captura delante (Recortes de Windows, ShareX, Greenshot, Lightshot, OBS) se queda, para que puedas hacer la captura.
- Repetir la misma búsqueda en 5 minutos reutiliza el resultado sin preguntar al trade.
- Las ventanas sobre el juego no aparecen en Alt+Tab; solo la ventana principal.
- **Tipografía del juego (opcional):** el panel usa las versalitas de Fontin SmallCaps si las tienes instaladas o copias `Fontin-SmallCaps.ttf` en `%APPDATA%\exileCompanion\fonts\`. Su licencia no permite incluirla en la app, así que no viene con ella; sin la fuente, las versalitas se imitan con la tipografía por defecto.

Para leer el objeto, la app envía al juego **una sola** combinación de copia por pulsación: `Ctrl+Alt+C` (copia avanzada, con tiers) o `Ctrl+C`, a elegir en **Ajustes**. Después deja tu portapapeles como estaba.

### Alijo

Muestra lo que tienes en tus **pestañas públicas** y cuánto vale. Se lee del trade oficial con tu nombre de cuenta, sin iniciar sesión.

<p align="center"><img src="assets/screenshots/stash.png" alt="Pestaña Alijo: pestaña cuádruple dibujada como en el juego con los iconos oficiales y una etiqueta de valor por objeto; a la derecha, los objetos más valiosos y la evolución del total" width="820"></p>

1. En la pestaña **Alijo**, escribe tu cuenta del trade (`Nombre#1234`, como aparece en tus anuncios).
2. Pulsa **Actualizar**. La app busca tus anuncios y dibuja cada pestaña con sus objetos en su sitio, el icono oficial y una etiqueta corta con el valor (`<1ex`, `3ex`, `1.2div`).
3. Pulsa **Tasar** para calcular el valor de mercado:
   - **Currency y objetos intercambiables:** con la caché local de precios, al instante.
   - **Únicos:** con su precio histórico de poe2scout, al instante.
   - **Raros con mods bajos** (sin al menos 2 mods de tier 1–2, sin mods fracturados y sin +nivel de gemas): se dan por **sin valor de mercado** sin gastar búsquedas. Si quieres comprobarlos igualmente, pulsa **Tasar también los de mods bajos**.
   - **El resto de raros**, y únicos sin precio histórico: en cola con el price check, primero los más prometedores (precio que pides y mods buenos). El trade permite unas 15 búsquedas por minuto y 30 cada 5 minutos, y la app deja 2 s entre peticiones, así que una docena tarda alrededor de un minuto. El límite es por IP: si usas a la vez otra herramienta que consulte el trade (por ejemplo POE Overlay II), las dos comparten la cuota. Verás el progreso y el tiempo restante, y puedes **Detener** cuando quieras. Si haces un price check mientras tanto, el tuyo va primero.
   - Las tasaciones de menos de 24 h se reutilizan sin volver a preguntar al trade.

Qué ves:
- **Total** del alijo y de cada pestaña. Cada objeto suma su tasación o, si aún no está tasado, el precio que pides, si lo tiene (con `~` delante). Al lado, el **% tasado**: la parte del total que sale de precios de mercado.
- Vista **Alijos** (cuadrícula) o **Lista** (ordenada por valor). Al pasar el ratón, el objeto completo como en el juego.
- **Más valiosos**, **evolución** del total y **cambios** desde la actualización anterior: objetos nuevos, retirados o vendidos, y la variación del valor.

Cada **Actualizar** guarda un snapshot en local (90 días). No hay actualizaciones automáticas.

Qué pestañas salen:
- **Todas tus pestañas públicas**, con precio o sin él.
- **Pestañas privadas:** el trade no las ve. Haz price check del objeto y pulsa **Añadir al alijo**: se guarda en local en la pestaña «Privada (local)» con su valor estimado. Se quita desde la vista **Lista**.
- **No** sale la pestaña de mercader: lo que vendes por compra instantánea ya tiene su sitio en el juego.
- En las pestañas especiales (currency, mapas…) la posición es aproximada.
- Los objetos sin precio y sin tasar no suman al total hasta que pulses **Tasar**.

### Cuándo se conecta a Internet

| Momento | Qué descarga |
|---|---|
| Primer arranque, si no hay liga guardada | Lista de ligas |
| Al abrir PoE2 | Ligas y precios caducados |
| Cada 30 min **mientras el juego está abierto** | Precios (también los de únicos, de poe2scout) |
| Al pulsar Actualizar | Ligas y precios |
| Al ver en **Precios** fichas cuyo icono no está guardado | Ese icono, una sola vez (también con el juego cerrado, porque lo pides tú) |
| Price check de un único o raro | Una búsqueda y una lectura en el trade oficial y, como mucho una vez al día, la lista de stats del trade |
| Al pulsar **Actualizar** en Alijo | Búsquedas de tus anuncios (1 si tienes 100 o menos; si no, por categorías) y lecturas de 10 en 10 |
| Al pulsar **Tasar** | Una búsqueda y una lectura por cada raro sin tasación reciente, hasta terminar o hasta que pulses Detener |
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
| Caché de precios, historial diario por liga, historial de tus tasaciones y snapshots del alijo | `%LOCALAPPDATA%\exileCompanion\cache.sqlite` |
| Lista de stats del trade y bloqueos pendientes | `%LOCALAPPDATA%\exileCompanion\trade\` |
| Iconos oficiales descargados (unos pocos MB) | `%LOCALAPPDATA%\exileCompanion\icons\` |
| Historial de ligas terminadas (si eliges *Archivar*) | `%LOCALAPPDATA%\exileCompanion\archive-<liga>.sqlite` |
| Logs (se guardan 7 días) | `%LOCALAPPDATA%\exileCompanion\logs\` |
| Arranque con Windows (opcional) | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\exileCompanion` |

Borrar la caché no afecta a la configuración. Ejemplo de `config.toml` (si un valor no es válido se usa el valor por defecto y se registra un aviso en el log):

```toml
league = "Conquerors of Wraeclast"   # si falta, se usa la liga vigente
account = "Nombre#1234"              # cuenta del trade para el alijo (opcional)
reference_currency = "exalted"       # exalted | divine | chaos
refresh_minutes = 30                 # 10..=240
autostart = false

[hotkeys]                            # "" = sin asignar
"overlay.toggle" = "Alt+Shift+O"
"window.show" = "Alt+Shift+W"
"overlay.demo_panel" = "Alt+Shift+P"
"pricecheck.run" = "Alt+D"
"stash.toggle" = "Alt+Shift+S"

[price_check]
copy_chord = "Ctrl+Alt+C"           # o "Ctrl+C"

[overlay.panels.status]              # posición relativa al juego (0–1)
x = 0.01
y = 0.02
visible = true
```

## Privacidad y normas de GGG

Lo que la app **no hace**:
- **No lee ni escribe la memoria del juego**, no inyecta código y no toca sus archivos. Para saber dónde está la ventana del juego usa solo eventos públicos de Windows.
- **No automatiza nada.** Cada atajo produce como mucho una acción. La única tecla que se envía al juego es una combinación de copia por pulsación del atajo de price check (lo que GGG permite).
- **No guarda datos de otros jugadores.** Los anuncios del trade (incluida la cuenta del vendedor, como en la web del trade) solo se muestran en el panel: no se guardan ni se escriben en el log. Del alijo solo se guardan tus propios anuncios.
- **No consulta el trade por su cuenta.** Cada búsqueda la provoca una pulsación tuya: el atajo del price check, **Actualizar** o **Tasar** (la cola es la continuación de esa pulsación y se puede detener).

Lo que la app **sí hace**:
- **Conexiones salientes:** solo a `poe.ninja` y `api.poe2scout.com` (precios), a `assets.poe.ninja` y `web.poecdn.com` (iconos de los objetos) y a `www.pathofexile.com/api/trade2` (price check, de forma anónima), con un User-Agent genérico (`exileCompanion/<versión>`). Respeta `Retry-After` y espera cada vez más entre reintentos cuando hay errores. En el trade sigue sus cabeceras de límite de peticiones con margen (una petición, o el 10 % en las reglas grandes), deja al menos 2 s entre peticiones, reutiliza durante 5 minutos el resultado de una búsqueda repetida y si te bloquea, lo respeta aunque reinicies la app. Los iconos se descargan como mucho de 4 en 4, solo los que estás viendo, y se guardan en disco para no volver a pedirlos.
- **Telemetría:** ninguna. Los logs no guardan cuentas, cookies ni rutas de usuario.

Se comprueba en cada fase buscando en el código (`grep`) las llamadas prohibidas: `ReadProcessMemory`, `WriteProcessMemory`, `PROCESS_VM_READ` y `keybd_event`. `SendInput` solo puede aparecer una vez, en `crates/ec-win/src/input.rs` (la combinación de copia).

## Hoja de ruta

| Fase | Contenido | Sustituye a | Estado |
|---|---|---|---|
| 0 · base | Ventana, overlay, atajos, liga automática, caché local de precios y visor de precios con iconos | — | ✅ |
| 1 · price check | Precio del item bajo el ratón con un atajo | POE Overlay II (checker) | ✅ |
| 2 · alijo | Valor de las pestañas e historial de snapshots | POE Overlay II (alijo) | ✅ |
| 3 · mecánicas | Precios de recompensas de Ritual, Expedition y Breach | Divine Flow | ⏳ |
| 4 · build | Mejoras por slot calculadas con Path of Building 2 | Path of Assistant | ⏳ |
| 5 · farmeo *(opcional)* | Mapas, tiempos y beneficio por hora | Divine Flow (HUD) | ⏳ |
| 6 · asistente *(opcional)* | Chat con un LLM limitado a herramientas de solo lectura | Path of Assistant (chat) | ⏳ |

**1 · Price check.** Hecho: ver [Price check](#price-check).

**2 · Alijo.** Hecho: ver [Alijo](#alijo).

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
  ec-win     integración con Windows (todo el código unsafe): seguimiento de PoE2, foco, una instancia, autoarranque,
             HDR/DPI, portapapeles, la combinación de copia del price check, ventanas fuera de Alt+Tab y el
             recorte de memoria en reposo
  ec-prices  ligas, fuentes (poe.ninja, poe2scout), control de peticiones, caché SQLite, hilo de refresco
  ec-icons   iconos oficiales: descarga bajo demanda, caché en disco, decodificación PNG/WebP
  ec-items   parser del texto que copia el juego (normal y avanzado)
  ec-trade   price check en el trade oficial: stats, búsqueda, límite de peticiones, valor estimado
  ec-stash   alijo: pestañas desde tus anuncios, valoración por fuente, totales, diferencias entre snapshots
  app        binario exile-companion: ventana principal, visor de precios, overlay, panel del price check,
             icono junto al reloj (egui/eframe + glow)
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

Parte del parser de objetos está portada de [Path of Assistant](https://github.com/ariftahab/path-of-assistant) (MIT); ver `third_party/path_of_assistant/`.
