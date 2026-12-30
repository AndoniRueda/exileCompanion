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
| **Estado** | Fases 0 (base y visor de precios), 1 (price check) y 2 (alijo) completadas. Fase 3 (precios de recompensas de Ritual y Expedition) hecha, pendiente de probar en el juego. Fase 4 (mejoras de build con Path of Building 2, presupuesto y objetos reales del trade) en pruebas. |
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
| `Alt+C` | **Comparar** el objeto bajo el cursor **con tu build** (qué haría en cada slot donde encaja) |
| `Alt+Shift+S` | **Alijo** sobre el juego (`Esc` o el mismo atajo lo cierran) |
| `Alt+Shift+R` | **Precios de las recompensas** de Ritual (Favours) y Expedition (Runeshape, vendedores) |
| `Alt+Shift+B` | **Build y mejoras** sobre el juego (`Esc`, el mismo atajo o cambiar de aplicación la cierran) |
| `Alt+Shift+P` | Panel interactivo de prueba (acepta clics; `Esc` lo cierra y devuelve el foco al juego) |

Se cambian en la pestaña **Atajos**: *Cambiar*, pulsar la combinación y listo. La app avisa si eliges una combinación que ya usa otra acción o que pertenece al juego o al sistema (`Ctrl+C`, `Ctrl+Alt+C`, `Alt+F4`…).

### Ventana principal

| Pestaña | Qué hace |
|---|---|
| **Estado** | Estado de PoE2, del overlay y de los precios, y avisos (pantalla completa, HDR, liga terminada…) |
| **Precios** | Visor al estilo del Currency Exchange del juego: categorías a la izquierda, buscador y fichas de 4 en 4 con el icono oficial, el nombre y el precio. Las variantes de un objeto (Chaos Orb → Greater → Perfect) aparecen juntas y primero. Al pulsar una ficha se abre su detalle (valor en Exalted y Divine, gráfica de 7 días, categoría, fuente y antigüedad). Incluye currency, runas, omens, Breach, Expedition, Delirium, Abyss, esencias, soul cores, ídolos, gemas y Verisium |
| **Alijo** | Tus pestañas públicas dibujadas como en el juego, con el valor de cada objeto, el total y su evolución (ver [Alijo](#alijo)) |
| **Build** | Tu personaje y su versión mejorada según una guía, calculados con Path of Building 2: equipo, árbol de pasivas dibujado y gemas (ver [Build y mejoras](#build-y-mejoras)) |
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

Muestra lo que tienes en tus **pestañas públicas** y cuánto vale. Se lee del trade oficial con tu nombre de cuenta y tu sesión: GGG ya no deja buscar los anuncios de una cuenta sin sesión iniciada.

<p align="center"><img src="assets/screenshots/stash.png" alt="Pestaña Alijo: pestaña cuádruple dibujada como en el juego con los iconos oficiales y una etiqueta de valor por objeto; a la derecha, los objetos más valiosos y la evolución del total" width="820"></p>

1. En la pestaña **Alijo**, escribe tu cuenta del trade (`Nombre#1234`, como aparece en tus anuncios).
2. Inicia sesión para que la app pueda leer tus anuncios. Dos formas:
   - **Iniciar sesión en GGG** (recomendado): abre la página de login real de `pathofexile.com` en una ventana aparte (incluye el login por Steam si tu cuenta es de Steam). Inicias sesión tú; la app no ve tu contraseña ni el 2FA. Al entrar, guarda tu sesión y cierra la ventana. El navegador solo vive durante ese login, en un proceso aparte, con un perfil temporal que se borra al terminar.
   - **A mano:** pega tu **POESESSID**, la cookie de sesión de `pathofexile.com` (en el navegador, con la sesión iniciada: `F12` → Aplicación/Almacenamiento → Cookies → `POESESSID`).

   De cualquiera de las dos formas, la sesión se guarda **cifrada con la protección de datos de Windows (DPAPI)**: solo tu usuario de Windows, en este equipo, puede descifrarla, y copiar el archivo a otro equipo no sirve. Solo se envía a `www.pathofexile.com` al leer **tus** anuncios; el price check y el resto de búsquedas siguen siendo anónimas. Da acceso a tu cuenta: no la compartas. Se borra con **Borrar sesión** y deja de valer al cerrar sesión en la web.
3. Pulsa **Actualizar**. La app busca tus anuncios y dibuja cada pestaña con sus objetos en su sitio, el icono oficial y una etiqueta corta con el valor (`<1ex`, `3ex`, `1.2div`).
4. Pulsa **Tasar** para calcular el valor de mercado:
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

### Recompensas de Ritual y Expedition

Con la ventana de recompensas abierta, pulsa `Alt+Shift+R`. La app toma **una** captura del juego, la analiza en tu PC y pinta encima de cada recompensa su precio, con la más valiosa resaltada en dorado.

- **Ritual (Favours):** el juego solo muestra los iconos, así que cada recompensa se reconoce comparando su icono con los iconos oficiales (únicos, omens, currency…). Las piezas raras o normales salen con «price check»: míralas con `Alt+D`.
- **Valor por Tribute:** si al pulsar tienes el ratón sobre una recompensa, su etiqueta añade el valor por cada 1000 Tribute (el coste se lee de su tooltip).
- **Runeshape y vendedores de Expedition:** se lee el texto («1x Ancient Rune of Blades») y se pone el precio a la derecha de cada línea.
- Las etiquetas desaparecen con `Esc`, con el mismo atajo o al cambiar de aplicación.

Notas:
- **Privacidad:** la captura se analiza en memoria con el reconocimiento de texto que trae Windows y se descarta al terminar; nunca sale de tu PC ni se guarda.
- **Primera vez:** la app descarga los iconos oficiales que usa para reconocer (unos 15 MB, una sola vez) desde los mismos CDN que el visor de Precios.
- **Requisitos:** juego en *ventana sin bordes* y algún idioma de Windows con reconocimiento de texto (español, inglés…), que es lo habitual.

### Build y mejoras

Necesita **Path of Building 2** instalado (gratuito, de la comunidad: [PathOfBuilding-PoE2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/releases)). La app usa **su propio motor de cálculo**, así que los números son los de PoB2 y se actualizan cuando actualizas PoB2.

**Tu personaje («Actual»).** La app elige sola tu build importada más reciente de PoB2: la que PoB2 marca al importar un personaje. También puedes elegir otra o pegar un código de PoB.
- Para ponerla al día, pulsa **Actualizar en PoB2**. Se abre PoB2 (o se trae al frente); allí pulsas *Import* y guardas con `Ctrl+S`.
- La app detecta el guardado y recalcula sola.

**La guía.** Pega una vez el **código de PoB de la guía**, por ejemplo el que da Mobalytics, y queda guardada. La app sugiere la etapa según tu nivel (Act 1…Endgame) y recuerda la que elijas. Las guías `.build` del planificador del juego siguen valiendo para comparar slot a slot.

**Dos loadouts lado a lado: Actual y Mejorado**, con sus totales arriba (DPS, vida, ES, EHP, resistencias), calculados por PoB2.
- **Equipo:** dos muñecos con la distribución del inventario del juego, Actual y Mejorado, con el icono de cada objeto (o la silueta del slot con el color de su rareza si aún no se conoce su icono). Al pasar el ratón sale el objeto con el estilo del juego y cada mod con un borde de color:
  - verde: tier alto; amarillo: hay un tier mejor que puedes llevar; rojo: no aporta a tu build, con el mod propuesto debajo.
  - El tooltip es el de PoB2 con el estilo del juego (cabecera por rareza, propiedades, requisitos, mods y ambientación), y sobre cada mod se indica si es prefijo o sufijo y su tier.

  Con un clic se abre el detalle del slot: lo mejor entre tu item, el de la guía y la propuesta calculada (*asequible*, *lo mejor ahora* o *dentro de unos niveles*, con «espera al nivel N»), con su origen y su ganancia. Además:
  - **Tasar** hace **una** búsqueda en el trade para darte un precio orientativo;
  - **Buscar en trade** solo abre el navegador;
  - **Calcular todo** calcula las propuestas de todos los slots.
- **Pasivas:** el árbol con los iconos y marcos de PoB2, que se arrastra y se amplía con la rueda. Se distingue lo tuyo y de la guía, lo que añadir, lo que quitar y lo pendiente para más nivel. Al pasar el ratón por un nodo se ven sus stats y lo que aporta. Al lado, la lista de cambios ordenada por ganancia, los puntos a tu nivel y el coste de respec.
- **Gemas:** cada skill con sus supports como fichas con borde de color frente a la guía:
  - verde: como en la guía;
  - amarillo: la guía lleva una versión superior del mismo support;
  - rojo: la guía lleva otro que sube tu DPS, y se muestra debajo;
  - morado: la guía lleva otro, pero el tuyo rinde más (*ya llevas un support que mejora la estadística frente al de la guía*);
  - lo que falta o sobra, aparte.

  Las skills llevan su icono de PoB2. Al pasar el ratón sale el tooltip de la gema como en el juego (etiquetas, nivel, coste, descripción y stats) y la diferencia de DPS de cada cambio. Los supports sin icono llevan un círculo con el color de su atributo.

Mejorado nunca empeora tu build: equipo, gemas y árbol de la guía solo entran si suben el total. Si no, la app lo avisa y los cambios siguen visibles en su subvista.

**Presupuesto y objetos reales.**
- **Presupuesto:** cantidad y moneda (Exalted, Chaos o Divine; se cambia cuando quieras, porque al inicio de liga se usan Ex o Chaos y después Divines).
  - Vale para toda la build, y cada slot puede tener el suyo. Se aplica como precio máximo en *Buscar en trade*, *Tasar* y *Buscar objetos reales*.
  - **Usar mi currency** pone como presupuesto el valor de la currency de tus pestañas públicas ya leídas en Alijo.
- **Buscar objetos reales** (en el detalle de un slot): **una** búsqueda en el trade con los mods de la mejor propuesta y tu presupuesto. PoB2 calcula cada anuncio en tu build.
  - Se muestran los 5 mejores con su precio en tu moneda, la ganancia, la ganancia por unidad de moneda y el antes y el después de DPS, EHP y resistencias.
  - Los que no puedes llevar por nivel salen marcados con el motivo.
  - **Abrir búsqueda** abre la búsqueda en el navegador. **Copiar mensaje** copia el mensaje de compra del vendedor, para pegarlo tú en el chat.
- **Plan de compras:** marca los slots (por defecto, los flojos que se pueden mejorar) y la app reparte el presupuesto entre ellos para que la build mejore lo máximo posible. Después calcula con PoB2 los totales con todo lo elegido puesto a la vez.
  - Hace una búsqueda por slot, en cola, respetando los límites del trade, y se puede **Detener**: el reparto se hace con lo leído hasta entonces.
- **Comparar con tu build (`Alt+C`):** con el ratón sobre un objeto, `Alt+C` muestra qué haría en tu build, en un panel aparte del price check (que sigue en `Alt+D`). Por cada slot donde encaja el objeto (p. ej. los dos anillos o las dos armas) da el veredicto *mejora*, *igual* o *peor* y el detalle de PoB2: en verde lo que ganas, en rojo lo que pierdes. Si encaja en varios slots, se ven **uno al lado del otro**. Si el motor de PoB2 está cerrado, lo abre.

Notas:
- Frascos y charms solo se valoran por sus mods: PoB2 no los cuenta siempre activos.
- **Memoria:** el motor de PoB2 corre en un proceso aparte (el mismo `.exe`) y ocupa unos 310 MB mientras usas la build, casi todo datos del propio PoB2.
  - Al calcular con una guía sube unos segundos. Después la app reinicia el motor sola para que la memoria vuelva.
  - El motor se cierra a los 90 s de cerrar la pestaña y la ventana.
  - La propia app pasa de unos 49 MB en reposo a unos 83 MB con Equipo a la vista (iconos e imágenes) y unos 98 MB en Pasivas (los iconos del árbol, que se leen en menos de 0,1 s); al cerrar la pestaña vuelve al reposo.
- **Solo lectura:** la app lee tu instalación de PoB2 y tus builds, pero nunca los modifica. El motor no tiene acceso a la red.
- **Imágenes:** las siluetas, cabeceras e iconos del árbol se leen de tu instalación de PoB2 solo mientras ves la pestaña Build (las del árbol, solo en Pasivas) y se sueltan al salir; no se copian a ningún sitio. Los raros, mágicos y gemas toman su icono de los anuncios del trade que la app ya lee (price check, Tasar, objetos reales, alijo): el arte depende solo de la base, así que se guarda «base → icono» en la caché local, sin ninguna petición extra. Mientras una base no haya aparecido en ningún anuncio, se ve la silueta del slot o el círculo del atributo.
- **¿Por qué no lee tu personaje directamente del juego?** Las herramientas que lo hacen usan la API oficial de GGG con una aplicación registrada, y **GGG no admite aplicaciones nuevas ahora mismo**. Usar la conexión de PoB2 o leer el juego iría contra sus normas, así que la app se apoya en la importación oficial de PoB2. La conexión propia está prevista para cuando GGG la permita.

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
| Primera pulsación de `Alt+Shift+R` | Los iconos oficiales que faltan para reconocer recompensas (una sola vez, ~15 MB) |
| Al pulsar **Tasar** en una propuesta de mejora | Una búsqueda y una lectura en el trade (**Buscar en trade** solo abre el navegador) |
| Al pulsar **Buscar objetos reales** | Una búsqueda y una lectura en el trade |
| Al pulsar **Plan de compras** | Una búsqueda y una lectura por slot marcado, en cola, hasta terminar o hasta que pulses Detener |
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
| Caché de precios, historial diario por liga, historial de tus tasaciones, snapshots del alijo e iconos por base vistos en el trade | `%LOCALAPPDATA%\exileCompanion\cache.sqlite` |
| Lista de stats del trade, bloqueos pendientes y tu sesión del trade cifrada con DPAPI (`session.dpapi`) | `%LOCALAPPDATA%\exileCompanion\trade\` |
| Iconos oficiales descargados (unos pocos MB) | `%LOCALAPPDATA%\exileCompanion\icons\` |
| Historial de ligas terminadas (si eliges *Archivar*) | `%LOCALAPPDATA%\exileCompanion\archive-<liga>.sqlite` |
| Última build y guía pegadas como código | `%LOCALAPPDATA%\exileCompanion\build\` (`last.xml`, `guide.xml`) |
| Carpeta temporal del motor de PoB2 (para que nunca toque tu `Settings.xml`) | `%TEMP%\exileCompanion-pob2\` |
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
"pricecheck.compare" = "Alt+C"
"stash.toggle" = "Alt+Shift+S"
"mechanics.scan" = "Alt+Shift+R"
"build.toggle" = "Alt+Shift+B"

[price_check]
copy_chord = "Ctrl+Alt+C"           # o "Ctrl+C"

[build]                              # todo opcional
pob2_dir = 'C:\ruta\Path of Building Community (PoE2)'   # si no se encuentra sola
last_build = "code"                  # ruta del XML o "code"; la app lo recuerda sola
character_build = 'C:\ruta\build.xml'        # si no, tu personaje importado más reciente
guide_source = "code"                # guía de PoB2: "code" o la ruta de un XML
guide = "Nombre de la guía .build"

[build.budget]                       # amount = 0: sin límite
amount = 2.5
currency = "divine"                  # exalted | chaos | divine

[build.budget_slot."Ring 1"]         # presupuesto propio de un slot (opcional)
amount = 50
currency = "exalted"

[overlay.panels.status]              # posición relativa al juego (0–1)
x = 0.01
y = 0.02
visible = true
```

## Privacidad y normas de GGG

Lo que la app **no hace**:
- **No lee ni escribe la memoria del juego**, no inyecta código y no toca sus archivos. Para saber dónde está la ventana del juego usa solo eventos públicos de Windows.
- **No envía capturas a ningún sitio.** El atajo de recompensas toma una captura por pulsación (nunca en bucle) y la analiza en memoria.
- **No automatiza nada.** Cada atajo produce como mucho una acción. La única tecla que se envía al juego es una combinación de copia por pulsación del atajo de price check (lo que GGG permite).
- **No guarda datos de otros jugadores.** Los anuncios del trade (incluida la cuenta del vendedor, como en la web del trade) solo se muestran en el panel: no se guardan ni se escriben en el log. Del alijo solo se guardan tus propios anuncios.
- **No consulta el trade por su cuenta.** Cada búsqueda la provoca una pulsación tuya: el atajo del price check, **Actualizar** o **Tasar** (la cola es la continuación de esa pulsación y se puede detener). En las mejoras de build, cada **Tasar** y cada **Buscar objetos reales** es una sola búsqueda; el **Plan de compras** es una cola de una búsqueda por slot que se puede detener. **Copiar mensaje** solo copia el texto: la app no envía nada al juego.
- **No toca Path of Building 2.** Lee su instalación y tus builds en solo lectura; su motor corre sin red ni interfaz, con una carpeta de usuario temporal. Nunca usa la conexión de PoB2 con GGG (ni su token ni su identificador de aplicación) y nunca le envía clics ni teclas: **Actualizar en PoB2** solo lo abre o trae su ventana al frente.

Lo que la app **sí hace**:
- **Conexiones salientes:** solo a `poe.ninja` y `api.poe2scout.com` (precios), a `assets.poe.ninja` y `web.poecdn.com` (iconos de los objetos) y a `www.pathofexile.com/api/trade2` (price check de forma anónima; solo la lectura de tu alijo lleva tu sesión), con un User-Agent genérico (`exileCompanion/<versión>`). Respeta `Retry-After` y espera cada vez más entre reintentos cuando hay errores. En el trade sigue sus cabeceras de límite de peticiones con margen (una petición, o el 10 % en las reglas grandes), deja al menos 2 s entre peticiones, reutiliza durante 5 minutos el resultado de una búsqueda repetida y si te bloquea, lo respeta aunque reinicies la app. Los iconos se descargan como mucho de 4 en 4, solo los que estás viendo, y se guardan en disco para no volver a pedirlos. Al **iniciar sesión en GGG** desde el Alijo se abre, solo durante ese login, una ventana con el runtime de WebView2 del sistema (incluido en Windows 11) que navega a `www.pathofexile.com` y a tu proveedor de login (p. ej. Steam), como lo haría un navegador; es un proceso aparte y corto, con un perfil temporal que se borra al terminar.
- **Telemetría:** ninguna. Los logs no guardan cuentas, cookies ni rutas de usuario.

Se comprueba en cada fase buscando en el código (`grep`) las llamadas prohibidas: `ReadProcessMemory`, `WriteProcessMemory`, `PROCESS_VM_READ` y `keybd_event`. `SendInput` solo puede aparecer una vez, en `crates/ec-win/src/input.rs` (la combinación de copia), y la captura de pantalla solo en `crates/ec-win/src/capture.rs`, llamada una vez por pulsación del atajo de recompensas. Fuera de `ec-win`, el único `unsafe` es `crates/ec-build/src/lua.rs`: las ocho funciones de la API de Lua del `lua51.dll` de tu PoB2.

## Hoja de ruta

| Fase | Contenido | Sustituye a | Estado |
|---|---|---|---|
| 0 · base | Ventana, overlay, atajos, liga automática, caché local de precios y visor de precios con iconos | — | ✅ |
| 1 · price check | Precio del item bajo el ratón con un atajo | POE Overlay II (checker) | ✅ |
| 2 · alijo | Valor de las pestañas e historial de snapshots | POE Overlay II (alijo) | ✅ |
| 3 · mecánicas | Precios de recompensas de Ritual, Expedition y Breach | Divine Flow | ✅ (pendiente de probar en el juego) |
| 4 · build | Personaje y loadout mejorado según una guía (equipo, árbol y gemas), calculados con Path of Building 2 | Path of Assistant | 🧪 en pruebas |
| 5 · farmeo *(opcional)* | Mapas, tiempos y beneficio por hora | Divine Flow (HUD) | ⏳ |
| 6 · asistente *(opcional)* | Chat con un LLM limitado a herramientas de solo lectura | Path of Assistant (chat) | ⏳ |

**1 · Price check.** Hecho: ver [Price check](#price-check).

**2 · Alijo.** Hecho: ver [Alijo](#alijo).

**3 · Mecánicas.** En pruebas: ver [Recompensas de Ritual y Expedition](#recompensas-de-ritual-y-expedition). Los precios de Breach (splinters, breachstones, catalysts) están en el price check y en la categoría Breach del visor.

**4 · Build.** En pruebas: ver [Build y mejoras](#build-y-mejoras).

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
             HDR/DPI, portapapeles, la combinación de copia del price check, ventanas fuera de Alt+Tab,
             captura de pantalla, OCR de Windows y el recorte de memoria en reposo
  ec-prices  ligas, fuentes (poe.ninja, poe2scout), control de peticiones, caché SQLite, hilo de refresco
  ec-icons   iconos oficiales: descarga bajo demanda, caché en disco, decodificación PNG/WebP
  ec-items   parser del texto que copia el juego (normal y avanzado)
  ec-trade   price check en el trade oficial: stats, búsqueda, límite de peticiones, valor estimado
  ec-stash   alijo: pestañas desde tus anuncios, valoración por fuente, totales, diferencias entre snapshots
  ec-vision  recompensas: ventana por su título (OCR), rejilla de Favours, reconocimiento por icono y texto
  ec-build   build: motor de PoB2 en un proceso aparte (lua51.dll + headless.lua), códigos de PoB, nota de
             cada slot, propuestas de mejora, búsqueda de trade, guías (PoB2 y .build), árbol de pasivas
             (tree.json e imágenes .dds.zst de PoB2), supports frente a la guía y loadout mejorado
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

De [Path of Assistant](https://github.com/ariftahab/path-of-assistant) (MIT) vienen parte del parser de objetos, el `headless.lua` que ejecuta el motor de Path of Building 2 sin interfaz y la lógica de valoración, mejoras y guías (portada a Rust); ver `third_party/path_of_assistant/`. [Path of Building 2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2) no se incluye: se usa tu instalación.
