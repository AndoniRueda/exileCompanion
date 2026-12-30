# Path of Assistant

- Proyecto: https://github.com/ariftahab/path-of-assistant
- Licencia: MIT (ver `LICENSE` en esta carpeta).

## Código copiado

- `headless.lua`: copia literal de `backend/app/pob_engine/headless.lua` (commit `f7b2a84206c11647872f02aa28ed5f8d379bb5e2`, 2026-12-29). Ejecuta los módulos de cálculo de la instalación de Path of Building 2 del usuario sin interfaz. `crates/ec-build` lo incrusta en el ejecutable.

## Código portado a Rust

- `crates/ec-items`: parte del parser de objetos, de `backend/app/item_parser.py` (v1.11.1). Incluye la división en secciones, la limpieza de la copia avanzada (cabeceras `{ … }` y rangos `+78(70-84)`) y el reconocimiento de líneas de metadatos.
- `crates/ec-build`, desde el mismo commit:
  - `src/rating.rs` (nota de cada slot): `backend/app/item_ratings.py`;
  - `src/upgrades.rs` y `src/trade_spec.rs` (mejoras y búsqueda de trade): `backend/app/item_upgrades.py`;
  - `src/guide.rs` (guías `.build`): `backend/app/build_guide.py`.
