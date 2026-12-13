# EvolGit · Slice 5 · T12 — informe del usuario (Windows y Debian WSL 2)
<!-- Transcrito por el parent desde el mensaje del usuario del 2026-12-12. Cuerpo y Anexo A verbatim; del Anexo B se conservan solo el fallo del test y los errores de Clippy (el resto eran líneas "ok" y de compilación). -->

12 de diciembre de 2026 · feat/slice-5-working-tree-actions · b311dac · Windows y Debian WSL 2

**Resultado parcial. T12 sigue abierto.** Stage file y Stage all incorporaron ediciones externas posteriores al diff en los dos ejecutores. Retry de archivo también lo hizo en Windows. Los hunks obsoletos se rechazaron. Clippy falla. Un test de procesos falló una vez y pasó en dos repeticiones. D7 sigue cerrado.

## Entorno y alcance
Windows 10.0.26300.10251, Git 2.54.0.windows.1, Rust 1.99.1 stable x86_64-pc-windows-msvc con rustfmt y Clippy, Cargo 1.99.1, Build Tools 2026 (VCTools), WebView2 158.0.4370.61, Node 26.3.1 y pnpm 12.26.0. WSL 2.7.13.0, kernel 6.18.33.2-2, Debian 13.6 WSL 2, Git 2.47.3. App y agente 0.0.0 del mismo commit.

Partí de main limpio. Ejecuté git fetch origin, git switch feat/slice-5-working-tree-actions y git log --oneline -1. Al terminar, git status --short --branch mostró la rama siguiendo a origin, sin cambios. No edité el proyecto ni hice commit o push en él. El único commit de preparación en cada repositorio desechable fue la base solicitada. Conservé los repositorios temporales para reproducir los resultados. Sus rutas pueden aparecer en recientes.

La interfaz observada es la aplicación Tauri de depuración con el frontend de producción, lanzada con cargo run -p evolgit-app. No probé un instalador de distribución. Distingo lo visto en pantalla, los datos de Git y las respuestas JSON-RPC. Para inspeccionar previews que la interfaz no ofrece, usé también target/debug/evolgit-agent.exe --stdio con Git nativo y el binario instalado en Debian con --stdio. No habilité Discard ni modifiqué sus guardas.

## Paso 2 · Windows
Las cifras indican aprobadas / fallidas / ignoradas.

| Comando | Exit | Resultado |
|---|---:|---|
| pnpm --dir ui install --offline | 0 | instalación correcta |
| pnpm --dir ui test | 0 | 708 / 0 / 0 en 33 archivos |
| pnpm --dir ui typecheck | 0 | correcto |
| pnpm --dir ui build | 0 | correcto |
| cargo test --workspace --offline | 101 | 289 / 1 / 1 hasta la interrupción |
| cargo clippy --workspace --all-targets --offline -- -D warnings | 101 | 4 errores |
| cargo fmt --all --check | 0 | correcto |
| cargo test -p evolgit-core --offline --lib repository::discard_probes | 0 | 11 / 0 / 0, 74 filtradas |
| cargo test -p evolgit-git --offline --lib stream::windows_tests::a_normal_run_does_not_kill_a_process_that_outlives_git -- --exact --nocapture | 0 | 1 / 0 / 0 |
| cargo test --workspace --offline --no-fail-fast | 0 | 421 / 0 / 1 |

Pasaron stage (8), stage_probe (7), worktree_diff (5) y Q1, Q2, Q4, Q5 y Q8. Los 11 probes incluyen otros seis casos. No se compilaron Q3, Q6, Q7 ni Q9 por cfg(unix), ni los demás tests exclusivos de Unix. El ignorado explícito fue inspect_repository_from_env. La suite de Cargo dentro de Debian no se ejecutó porque faltaban cargo en PATH y ~/.cargo/bin/cargo. Las pruebas reales de Debian de este informe usan el agente instalado.

### Fallos
- stream::windows_tests::a_normal_run_does_not_kill_a_process_that_outlives_git en crates/evolgit-git/src/stream/windows_tests.rs:181:5. Mensaje literal «the job handle closing at the end of a normal run killed a survivor». La causa no está establecida. Las dos repeticiones pasaron sin modificar código.
- Clippy en la compilación lib test de evolgit-app. Imports sin usar en src-tauri/src/ipc/base64.rs:3:16 (decode), tests.rs:10:28 (AgentClient, Launcher) y tests.rs:16:5 (base64, WarningDto, WslAgents). Métodos sin uso en src-tauri/src/ipc/handlers.rs:261:19, 275 y 319 (with_scan_entry_delay, with_clone_runner, insert_unc_for_test).

## Pasos 3 y 4 · Agente
Compilación cruzada correcta. rustup target add x86_64-unknown-linux-musl y cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl terminaron con exit 0. La compilación también pasó al repetirla. Copié el ELF a src-tauri/resources/agent/evolgit-agent y actualicé LastWriteTime antes del arranque. No hizo falta el plan B.

**Observado** · hello devolvió 4 antes y 5 después. El SHA-256 del recurso y de /home/pabloGNU/.local/share/evolgit/agent/0.0.0/evolgit-agent coincidió en c2de76da3cf96ab01f8adb7a1d182fe627f7c96a7fa09aefda79d02a94a0f20a.

**App** · Settings mostró “Not checked” inicialmente. Rescan mostró “Update available” y “Reinstall agent (Debian)”. Tras confirmar, “Agent installed in Debian.” e “Installed · 0.0.0”. La distribución estaba desactivada en EvolGit. La activé para las pruebas UNC y la devolví al estado inicial al terminar. La app indicó “Debian is turned off. Its agent stays installed.” Cerré la instancia de prueba.

## Cómo leer las evidencias
Los identificadores win, wsl y mnt distinguen Windows, Debian y Debian sobre NTFS. El anexo A reúne los estados de Git y las huellas SHA-256. Para cada captura se ejecutó `git --no-optional-locks -C <ruta>` con `ls-files -s`, `diff --cached`, `diff` y `status --porcelain=v2`. Las entradas de `ls-files -s` permiten comparar el contenido lógico del índice, cuyo archivo físico también contiene metadatos. Los nombres de las sesiones identifican mediciones de la interfaz, el protocolo o las trazas de Git.

| Ejecutor | Raíz de la interfaz | Sesiones auxiliares |
|---|---|---|
| Windows | C:\Users\ponti\AppData\Local\Temp\evolgit-t12-win | win-lf, win-crlf, win-rpc, win-conflict, win-race2 |
| Debian | /home/pabloGNU/t12 | wsl-rpc, wsl-crlf, wsl-conflict, wsl-race3 |
| Debian sobre NTFS | /mnt/c/Users/ponti/AppData/Local/Temp/t12-mnt | mnt-rpc |

Las rutas de Debian se abrieron con el prefijo `\\wsl.localhost\Debian`. Se usó git init -b main, identidad local t12, git add -A, git commit -m base y git worktree add -b linked en una carpeta hermana con sufijo -linked. Se modificaron las líneas 2 y 18 de a.txt. Los escenarios CRLF separados usan core.autocrlf=true. Se crearon archivos ignorados, texto anidado y binario.

## A–J · Resultados por ejecutor

### A · Staging
**Windows observado** · base → partial → unhunk dejó solo el primer hunk en el índice y luego lo retiró. El blob de a.txt pasó de 163160758b a 52469c7796 y volvió al original. El SHA-256 del archivo siguió siendo c9fac4a2492e7b41430c2abd283dd059c356830857faa0c1c0c64d798c6e1326. retry → unfile verificó el archivo completo. all → unall verificó las tres rutas. linked → linkedundo y linkedall → linkedunall actuaron sobre la enlazada, sin cambios en la principal. win-lf añade archivo individual en la enlazada.
**App Windows** · En parcial mostró simultáneamente Unstage hunk y Stage hunk, 0 fully staged files y a.txt Modified en Staged changes. Conservó “T12 borrador”. Se vieron 3 → 0 y 203 → 0 archivos completamente preparados.

**Debian observado** · Mismos blobs y bytes en base → partial → unhunk. retry → unfile, all → unall, linked → linkedundo y linkedall → linkedunall verificaron los cambios de índice sin cambiar la otra worktree. wsl-rpc cubre las seis operaciones en ambas. **App** · Conservó “T12 Debian” y mostró a.txt Modified, nested/sub/text.txt Added y z.bin Added en la enlazada. La pestaña de Windows conservó su borrador al volver.
**/mnt/c** · La app avisó “Slow path · WSL access to mounted Windows drives can be slower.” Los mismos blobs se observaron en base → partial → unhunk. mnt-rpc amplía la comparación a archivo, todo y enlazada. No se midió latencia comparable de estas acciones.

### B · R3-002
**Windows y Debian** · Expand all mostró “T12 nested text” en nested/sub/text.txt y “Binary file” para z.bin. El motor devolvió untracked con el texto y unavailable/binary para el binario. R3-002 no se reprodujo en este caso.

### C · Previews por ruta
**App en ambos** · Discard está deshabilitado. No se pudo abrir la confirmación, marcar una casilla, revisar los comandos en pantalla ni pulsar Cancel. No se atribuye a Cancel la ausencia de cambios del motor.
**Windows, protocolo nativo** · win-lf, win-conflict y win-race2. El modificado, el borrado y el cambio de modo del índice ofrecieron restoreHead. El renombrado y su origen, el conflicto de tres entradas, el ignorado, A.TXT y el repo anidado se rechazaron como invalid_path. No se probó una restauración con distinta capitalización. Windows no admite LF en nombres Win32 normales. has space.txt y -raro.txt conservaron su identidad. La selección simple excluyó 4 archivos nuevos por defecto, incluidos new.txt preparado y modificado de nuevo, el texto anidado y el binario. Con opt-in aparecieron restoreHead, deleteStagedNew y deleteUntracked. En la larga hubo 225 exclusiones.
**Debian, protocolo 5** · wsl-rpc, wsl-conflict y wsl-race3. Igual clasificación para los casos comunes. Se preservó también el salto de línea en el nombre. Hubo 5 exclusiones en el caso simple y 226 en el largo. Un repo interior impidió el opt-in masivo. La misma batería principal se repitió en mnt-rpc.
**Comprobación común** · En los pasos por ruta se encontró -- y nunca -x ni -d. restore y rm utilizaron --pathspec-from-file=- y --pathspec-file-nul. Los nombres se devolvieron por separado. clean incluyó -f y --. Los estados types, simple, nested, long, mode, conflict y sus respectivos after permiten comparar índice y bytes. No se ejecutó una eliminación real desde la app. El submódulo se cubrió en Windows mediante modified_submodule_is_not_a_discard_target.

**Control del índice en conflicto** · En ambos entornos cambió el SHA-256 físico entre conflict y conflictAfter, con entradas y archivos idénticos. Repetí el escenario midiendo después de cada comando en win-control y wsl-control. El cambio ocurrió en el propio git --no-optional-locks diff de la captura, antes del primer preview. Desde ese punto se mantuvo el mismo hash durante status y los dos previews rechazados.

### D · Confirmación y Stash
**Windows y Debian** · Controles de Discard deshabilitados, sin Undo visible. Texto de la app “Discard is unavailable until Undo is verified on Windows and WSL.” Stash deshabilitado con “Stash changes will be available in a later slice.” Las solicitudes de confirmación de hunk vía protocolo produjeron discard_unavailable y conservaron los estados. Mensaje del motor “Discard is unavailable because exact Undo has not been proven on Windows and WSL.” No se afirma cobertura exhaustiva de todas las rutas internas.

### E · Hunks y finales de línea
**Windows** · win-lf y win-crlf. **Debian** · wsl-rpc y wsl-crlf. En ambos, el paso sin preparar contenía apply -R --recount y el preparado completo apply -R --index. Se comprobó un solo encabezado @@, +first presente y +second ausente. El hunk staged de un archivo aún parcialmente preparado devolvió invalid_path. Tras eliminar el primer cambio y renumerar el siguiente, el preview antiguo y Stage devolvieron stale_snapshot. Las capturas external → stale son idénticas. Los probes de Windows sí ejercitaron ejecución en modo test. No se demostró reversión real CRLF de extremo a extremo, ni recuperación, ni ejecución en Debian.

### F · Lock y carrera al escribir
**Windows** · Creé .git/index.lock con New-Item. Se vio “Retrying… attempt 3 of 5”, después “Still busy”, Retry y Details. La ruta exacta fue C:/Users/ponti/AppData/Local/Temp/evolgit-t12-win/.git\index.lock. El ID NTFS siguió siendo 0x00000000000000000018000000068e1e. unhunk y lock coinciden. Al quitarlo manualmente durante Retry se vio una única invocación add antes del siguiente unstage y “Staged file · a.txt”.
**Colisión R3-001** · Al detectar el evento start de git add creé el lock, ya superada la comprobación previa. En la traza de la app, SID terminado en P00006090, Git dijo “Unable to create 'C:/Users/ponti/AppData/Local/Temp/evolgit-t12-win/.git/index.lock': File exists.” La UI mostró Still busy, Retry y Details. unfile → race sin cambio. El código index_locked se comprobó directamente en win-race2, donde el ID 6473924464686875 sobrevivió. Se observó el diagnóstico en inglés, sin inspeccionar el valor efectivo de LC_ALL.
**Debian** · Misma espera y opciones. Details mostró /home/pabloGNU/t12/.git/index.lock. Inodo 174156 antes y después. unhunk → lock sin cambios. Retiré el lock durante Retry y apareció “Staged file · a.txt”. La ejecución directa wsl-rpc registra los intentos y una escritura al liberar. No se contó por separado el número de procesos de la sesión gráfica WSL. En wsl-race3 se obtuvo index_locked tras la comprobación, con inodo 174618 intacto y sin escritura. En el primer intento wsl-race2 falló la lectura de la traza sobre /mnt/c con errno 61, no se creó el lock y Stage se aplicó. La repetición usó una traza dentro de Debian.
**Lecturas** · 2129 de 2129 arranques Git en la traza de la app y 780 de 780 en cada una de win-lf, wsl-rpc y mnt-rpc incluyeron --no-optional-locks. Las trazas del agente se capturaron en sesiones directas. No se atribuye esa medición a un watcher. Los locks de prueba se retiraron externamente.

### G · Ediciones externas
**Fallo reproducido.** Abrí el diff, añadí una línea al archivo ya modificado desde fuera y pulsé Stage file sin refrescar. La app dijo “Staged file · a.txt” y Git mostró +external-direct en el índice. El archivo de trabajo no cambió durante Stage. No apareció el aviso esperado.
- Windows directpre → directpost, blob 163160758b → cb9d4cbca5. Tras la colisión, external → drift con Retry incorporó +external, blob e5ff1d1f2e. Stage all en la enlazada aceptó +external-all, allpre → linkedall, blob 3d0caf456d.
- Debian directpre → directpost, blob 163160758b → 76bc0866ec. Stage all aceptó +external-all, allpre → all, blob f5041d0a0f. No se repitió Retry con deriva en la UI de Debian.
- En ambos, editar la línea del hunk sin preparar y pulsar Stage hunk dejó stagehpre y stagehpost idénticos. Aparecieron Changed y “a.txt changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.” El caso de Windows hpre → hpost fue Unstage de un hunk staged tras editar el árbol de trabajo, no el hunk del índice, y sí se aplicó.
- No se midieron watcher, debounce, coalescencia ni rechazo con actualización pendiente. La prueba anterior mide una edición real entre mostrar el diff y solicitar la escritura.

### H · Archivo bloqueado
**Windows** · Abrí a.txt con FileShare.None en otro proceso. Stage file devolvió “Git command failed. Git exited with code 128: error: open("a.txt"): Permission denied error: unable to index file 'a.txt' fatal: updating files failed”. Al liberar, unall y held coincidieron. Las vistas previas de archivo y lote por protocolo devolvieron invalid_path con os error 32, y Stage git_failed. Sesión win-race2. No se midieron efectos parciales de Discard porque D7 lo impide. **Debian** · No aplica el bloqueo exclusivo de Windows al sistema de archivos propio. No se ensayó el bloqueo cruzado sobre /mnt/c.

### I · Rendimiento y accesibilidad
Se añadieron 200 archivos con marcadores únicos, dos con 501 líneas y 198 con dos líneas. Expand all en cada enlazada mostró 203 rutas. Se muestreó el árbol de accesibilidad desde el clic. Son límites de observación, no tiempos de renderizado exactos.
- Windows mostró 56/200 marcadores a 17,135 s y 200/200 a 38,310 s. Foco visible sobre Split con Mayús+Tab.
- Debian mostró 103/200 a 4,644 s y 200/200 a 7,833 s. Foco visible sobre Collapse all con Tab. En ambos funcionó el plegado con teclado y perfpre → perfpost no cambió. Los binarios se identificaron en B.
- Narrator.exe no expuso una ventana controlable y no se observó NVDA activo. Lectura en voz alta pendiente. Tampoco se verificaron estabilidad completa del scroll, virtualización, fluidez por fotogramas, diffs de gran tamaño en MB ni retorno del foco en Cancel/Escape de Discard. Escape sí cerró el editor de commit conservando su borrador.

### J · Undo
**Ambos** · No existe en esta versión. D7 sigue cerrado. Sin evidencia de snapshots, restauración exacta, caducidad, invalidación, limpieza o recuperación tras fallo parcial. La ausencia de mutación al rechazar una acción no prueba recuperación.

## Pendiente para cerrar T12
Reevaluar la deriva de archivo, lote y Retry, Clippy y el fallo intermitente. Quedan sin verificar la confirmación interactiva, Cancel, el acceso a la lista completa en esa confirmación, la ejecución real y Undo bajo D7, las pruebas exclusivas de Unix dentro de Debian, el watcher, la accesibilidad con lector real y las limitaciones anotadas en E–I. No se realizó ningún cambio correctivo.

## Anexo A · Comparación de estados de Git (cambios externos que entraron en el índice)

| Entorno | Acción | Antes | Después | Línea sin revisar |
|---|---|---|---|---|
| Windows · principal | Retry | `163160758b` | `e5ff1d1f2e` | `+external` |
| Windows · principal | Stage file | `163160758b` | `cb9d4cbca5` | `+external-direct` |
| Windows · enlazada | Stage all | `163160758b` | `3d0caf456d` | `+external-all` |
| Debian · principal | Stage file | `163160758b` | `76bc0866ec` | `+external-direct` |
| Debian · principal | Stage all | `163160758b` | `f5041d0a0f` | `+external-all` |

(El registro completo por captura y las huellas SHA-256 A01–A09 / I01–I26 están en el mensaje original del usuario; las filas relevantes: win-directpre → win-directpost índice I07 → I10; win-external → win-drift I07 → I11; win-allpre → win-linkedall enlazada I08 → I14; wsl-directpre → wsl-directpost I19 → I21; wsl-allpre → wsl-all I19 → I17; win-stagehpre = win-stagehpost (I12); wsl-stagehpre = wsl-stagehpost (I19).)

## Anexo B · Extractos de los comandos fallidos

```text
---- stream::windows_tests::a_normal_run_does_not_kill_a_process_that_outlives_git stdout ----
thread 'stream::windows_tests::a_normal_run_does_not_kill_a_process_that_outlives_git' (22440) panicked at crates\evolgit-git\src\stream\windows_tests.rs:181:5:
the job handle closing at the end of a normal run killed a survivor
test result: FAILED. 40 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.74s
```

```text
error: unused import: `evolgit_wire::base64::decode`
 --> src-tauri\src\ipc\base64.rs:3:16
error: unused imports: `AgentClient` and `Launcher`
  --> src-tauri\src\ipc\tests.rs:10:28
error: unused imports: `WarningDto`, `WslAgents`, and `base64`
  --> src-tauri\src\ipc\tests.rs:16:5   (base64 l.16, WarningDto l.19, WslAgents l.24)
error: methods `with_scan_entry_delay`, `with_clone_runner`, and `insert_unc_for_test` are never used
   --> src-tauri\src\ipc\handlers.rs:261:19 (también 275 y 319)
error: could not compile `evolgit-app` (lib test) due to 4 previous errors
```

# Second run (2026-12-13, 2a9793e)

# EvolGit · Slice 5 · T12 · Segunda ronda en Windows y WSL
<!-- Transcrito por el parent desde el mensaje del usuario del 2026-12-13. Cuerpo verbatim; del anexo se conservan las tablas por entorno y los extractos (los bloques G1/G3/G7 de Windows y Debian son idénticos en forma salvo los valores indicados). -->

13 de diciembre de 2026 · `feat/slice-5-working-tree-actions` · `2a9793e04bc4308102bd07a408a40d79f65d93ba`

**Resultado parcial por G8.** En los tres entornos, Stage file, Stage all y Retry rechazaron contenido editado después de la revisión. Los rechazos conservaron las entradas y los bytes del índice, el contenido de los archivos y la otra worktree. El fallo de staging de la primera ronda no se reprodujo. **Un diff ya cargado puede seguir mostrando contenido antiguo al plegarlo y volverlo a abrir.** F5 actualizó la vista. Las pruebas automáticas pasaron.

| Caso | Windows nativo | Debian en /home | Debian en /mnt/c |
|---|---|---|---|
| G1 · Archivo modificado y revisión nueva | Rechazo y éxito | Rechazo y éxito | Rechazo y éxito |
| G2 · Lote en principal y enlazada | Ambos rechazados | Ambos rechazados | Ambos rechazados |
| G3 · Retry con edición y sin edición | Rechazo y éxito | Rechazo y éxito | Rechazo y éxito |
| G4 · Mismo tamaño y mtime | Rechazo | Rechazo | Rechazo en repetición válida |
| G5 · Nuevo, por archivo y lote | Ambos rechazados | Ambos rechazados | Ambos rechazados |
| G6 · Archivo exclusivo | Aviso específico y recuperación | Fuera de alcance | Bloqueo cruzado sin probar |
| G7 · Espera, anidados y gitlinks | Correcto, symlink pendiente | Correcto | Correcto |
| G8 · Reabrir diff cargado | Mostró versión antigua | Mostró versión antigua | Mostró versión antigua |
| G8 · Primera lectura obsoleta | Actualizó | Actualizó | Actualizó |

## 1. Entorno y procedimiento

- Windows 26H2, compilación 26300.10251. Git 2.54.0.windows.1, Rust 1.99.1 MSVC, Cargo 1.99.1, Node 26.3.1 y pnpm 12.26.0.
- WSL 2.7.13.0, Debian 13.6 en WSL 2, kernel 6.18.33.2-microsoft-standard-WSL2, Git 2.47.3. Git y build-essential ya estaban instalados. Se instaló Rust estable 1.100.1 y Cargo 1.100.1 mediante rustup 1.27.1 del paquete Debian extraído en `~/t12b-build/tools/usr/bin`. Ese directorio se añadió al PATH de la sesión de pruebas. No se modificó el perfil.
- El repositorio estaba limpio antes de ejecutar `git fetch origin`, `git switch feat/slice-5-working-tree-actions` y `git pull --ff-only`. Avanzó ocho commits desde `b311dac`. El estado final estaba limpio. No se editaron fuentes ni se hicieron commits o pushes.
- La interfaz fue la aplicación Tauri de depuración con el frontend de producción recompilado. Se abrieron únicamente clones desechables de las bases de T12, con una worktree hermana terminada en `-linked`. La interfaz mostró el aviso de ruta lenta al abrir /mnt/c. Se conservaron las carpetas temporales para reproducibilidad, incluidos los binarios grandes.

| Ejecutor | Ruta de prueba |
|---|---|
| Windows | `C:\Users\ponti\AppData\Local\Temp\t12b-n` |
| Debian | `\\wsl.localhost\Debian\home\pabloGNU\t12b-w` |
| Debian sobre NTFS | `\\wsl.localhost\Debian\mnt\c\Users\ponti\AppData\Local\Temp\t12b-m` |

**Fuentes de evidencia.** Observé los controles, el diff y los avisos en la aplicación. Comparé Git y los bytes fuera de ella. Para identificar los códigos de error repetí los casos en otros clones con sufijo `-p`, usando el ejecutable nativo de Windows o el agente instalado en Debian mediante JSON-RPC por stdio. Los códigos de esas sesiones se distinguen de los mensajes visibles. El anexo contiene las comparaciones de la aplicación.

## 2. Comprobaciones automáticas

Las cifras son aprobadas / fallidas / ignoradas. El único caso ignorado en cada ejecución de Cargo fue `inspect_repository_from_env`, optativo para un repositorio indicado por variable de entorno.

| Ejecutor | Comando | Exit | Resultado |
|---|---|---:|---|
| Windows | `cargo clippy --workspace --all-targets --offline -- -D warnings` | 0 | Sin los cuatro errores anteriores |
| Windows | `cargo test --workspace --offline --no-fail-fast` | 0 | 430 / 0 / 1 |
| Windows | `pnpm --dir ui test` | 0 | 717 / 0 / 0 en 33 archivos |
| Windows | `pnpm --dir ui typecheck` | 0 | Correcto |
| Windows | `pnpm --dir ui build` | 0 | Frontend actualizado |
| Debian | `cargo test -p evolgit-core -p evolgit-agent --offline` | 0 | 276 / 0 / 1 |

La ejecución Debian se hizo sobre el mismo commit en `/home/pabloGNU/t12b-build/src`. Se descargaron las dependencias con `cargo fetch --locked --target x86_64-unknown-linux-gnu` antes de la ejecución offline. Pasaron Q1–Q9, incluidos Q3, Q6, Q7 y Q9 exclusivos de Unix. Los totales de Debian corresponden a dos paquetes y los de Windows al workspace.

### Test de procesos de Windows

`cargo test -p evolgit-git --offline --lib stream::windows_tests::a_normal_run_does_not_kill_a_process_that_outlives_git -- --exact`: 5 repeticiones, exit 0, 1 / 0 / 0 cada una (0,70 s, 0,69 s, 0,69 s, 0,69 s, 0,71 s). En cada repetición se filtraron 40 casos. Cinco repeticiones satisfactorias no descartan la intermitencia de la primera ronda.

## 3. Compilación y reinstalación

Compilación cruzada `cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl` y arranque `cargo run -p evolgit-app` con exit 0. La copia y actualización de fecha se realizaron mediante sus equivalentes en Python. En Settings apareció primero «Not checked». Rescan mostró «Update available» y **Reinstall agent (Debian)**. Tras confirmar aparecieron «Agent installed in Debian.» e «Installed · 0.0.0». La respuesta hello confirmó protocolo 5. Se verificó el cambio por el contenido del binario, ya que el agente anterior también usaba protocolo 5.

| Binario | SHA-256 |
|---|---|
| Instalado antes de la prueba | `c2de76da3cf96ab01f8adb7a1d182fe627f7c96a7fa09aefda79d02a94a0f20a` |
| Recurso compilado e instalado tras la prueba | `81a286927e45fa236375a6ab1007b2b6cf2286b0fc4c4d33d8eae92cbf9683be` |

Se comparó el recurso con `sha256sum /home/pabloGNU/.local/share/evolgit/agent/0.0.0/evolgit-agent`. Debian estaba desactivada en EvolGit. Se activó para las pruebas y al terminar se restableció el ajuste anterior. La aplicación confirmó «Debian is turned off. Its agent stays installed.» y se cerró.

## 4. Resultados de G1–G8

### G1, G2, G4 y G5 · Ediciones después de revisar

**Observado en Windows, Debian y /mnt/c.** Tras abrir el diff añadí una línea externa, sin refrescar antes del clic. Stage file rechazó la operación. Al revisar el diff actualizado y repetir Stage file, el blob preparado coincidió byte a byte con el archivo nuevo. Stage all rechazó la deriva tanto en la principal como en la enlazada. La otra worktree permaneció intacta. Repetí las dos acciones con `new.txt` sin rastrear y con dos ediciones independientes. Ambas se rechazaron.

**App en los tres entornos.** Se vio la insignia `Changed` y el mensaje correspondiente al archivo. En el reintento válido se vio «Staged file · a.txt».

```text
a.txt changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.
new.txt changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.
```

**Protocolo.** En los tres ejecutores las pruebas directas de deriva devolvieron:

```json
{"code":-32000,"message":"The selected changes no longer match; refresh and review them again before staging or unstaging","data":{"code":"stale_snapshot"}}
```

**G4.** Se sustituyó un único carácter. En Windows y Debian se conservaron los 17 bytes de longitud y el mtime exacto mediante `os.utime`. En /mnt/c, con 20 bytes, el primer intento desde WSL perdió precisión temporal. Se excluyó como evidencia de igualdad. La repetición cambió X por Y desde Windows y restauró LastWriteTimeUtc. Windows registró 639327565880000000 ticks antes y después y Debian 1797159788000000000 ns en ambos casos. Se rechazó la operación también en esa repetición.

### G3 · Retry con lock real

| Entorno | Durante la espera con edición | Tras retirar el lock y pulsar Retry | Segunda prueba sin editar |
|---|---|---|---|
| Windows | Intento 1 de 5 observado | Changed, sin escritura | Staged file · a.txt |
| Debian | Intento 2 de 5 observado | Changed, sin escritura | Staged file · a.txt |
| /mnt/c | Intento 3 de 5 observado | Changed, sin escritura | Staged file · a.txt |

Creé `.git/index.lock` con creación exclusiva. Tras ver el contador, añadí una línea a `a.txt` durante la espera y dejé vencer los intentos para disponer de Retry. La aplicación mostró «Another Git process is using this repository (index.lock). Still busy». Antes de retirar el lock desde el proceso de prueba comprobé su identidad y tamaño. EvolGit no lo retiró en ninguno de los seis ciclos. En cada control sin edición, el índice final contenía exactamente los bytes revisados.

**Recuento de escrituras.** La traza de la app nativa muestra un único `git add -A -- a.txt` en el Retry válido, a las 10:55:39,845 UTC. La primera preparación válida de G1 ocurrió a las 10:55:00,665 UTC. No apareció otro add entre ambas. Para Debian y /mnt/c el recuento de un solo add se verificó en las sesiones directas del agente. En las sesiones gráficas WSL se comprobó el estado final, sin traza independiente de cada proceso Git interno. El protocolo devolvió `index_locked` en los bloqueos persistentes y `stale_snapshot` en el Retry con deriva.

### G6 · Archivo bloqueado en Windows

**Observado.** Otro proceso abrió `a.txt` con `FileShare.None`. Stage file y Stage all conservaron el índice. Mientras seguía el bloqueo pude preparar únicamente `new.txt`. Tras liberar, F5 y una nueva revisión permitieron preparar `a.txt`. Su SHA-256 coincidió antes y después del bloqueo. Durante la exclusión no era legible.

**App y protocolo.** Las dos operaciones dieron el mismo mensaje específico. El protocolo confirmó `stage_unreadable`.

```text
Cannot read a.txt for staging. Nothing was staged. Check access, then refresh and review again.
```

**No ejecutado.** G6 se pidió en Windows nativo. No se extrapola el comportamiento a una apertura exclusiva cruzando WSL.

### G7 · Operaciones válidas y error real de Git

- **Los tres entornos.** Tras editar, actualizar la revisión y esperar más de cinco segundos, Stage file preparó el contenido correcto. En las pruebas de protocolo se esperaron 5,3 s después de obtener el token y leer el diff. En la app, Stage all aceptó el repositorio anidado con historial. Al añadir otro sin commits, el lote falló sin modificar el índice.
- **Windows.** El protocolo aceptó también un submódulo presente. No se pudo crear el enlace roto por falta de privilegios (`[WinError 1314] El cliente no dispone de un privilegio requerido: 'absent' -> 'C:\Users\ponti\AppData\Local\Temp\t12b-n-p\dangling'`). No se modificaron los permisos del sistema.
- **Debian.** El agente aceptó sucesivamente el anidado con historial, el submódulo y el enlace simbólico roto.
- **/mnt/c.** La interfaz preparó seis rutas con los tres casos presentes simultáneamente. Git mostró modo 160000 en `inside` y `sub`, y 120000 en `dangling`.

Mensajes al incluir el repositorio sin commits (protocolo `git_failed`, no presentado como problema de acceso):

```text
Windows
Git command failed. Git exited with code 128: error: 'emptyrepo/' does not have a commit checked out error: unable to index file 'emptyrepo/' fatal: adding files failed

Debian y /mnt/c
Git command failed. Git exited with code 128: error: 'emptyrepo/' does not have a commit checked out fatal: adding files failed
```

### G8 · Discrepancia reproducible al reabrir un diff cargado

**Pasos.** Con el diff de `a.txt` visible, añadí la línea `G8` fuera de la aplicación. Plegué el archivo y volví a abrirlo sin F5. La línea nueva estaba en disco y faltaba en la vista. Al ser una discrepancia visual, no hubo excepción ni salida de un test fallido.

| Entorno | Observado al volver a abrir | Mensaje y estado |
|---|---|---|
| Windows, enlazada | Seguía en +2 −24 y terminaba en G2L | Se mantuvo el aviso anterior de G2. Sin lectura nueva de diff en la traza entre 10:57:14 y 10:57:21 UTC |
| Debian, enlazada | Seguía en +2 −24 y terminaba en G2L | Permaneció el aviso anterior de G2, sin la línea G8 |
| /mnt/c, principal | Seguía en +1 −24 y solo mostraba initial como alta | Sin Changed nuevo. F5 mostró +2 −24 y G8 |

El resultado concuerda con `ui/src/view/working-tree.ts:99–110`. La función load filtra los lados que ya están en caché y vuelve a pedir los ausentes o diferidos. La actualización de `ui/src/view/staging.ts:98–120` se activa al recibir una lectura obsoleta. Reabrir una entrada que ya está cargada puede omitir esa lectura. Las verificaciones de escritura siguieron protegiendo el índice.

**Caso de control.** Plegué todo, pulsé F5, edité desde fuera y abrí el archivo por primera vez con la revisión anterior. En los tres entornos se mostró el contenido nuevo, incluida la línea `G8lazy`, la insignia Changed y el aviso «a.txt changed on disk. The diff was refreshed. Review it before staging.» En Windows se registraron dos lecturas del diff a las 10:57:35,613 y 10:57:37,024 UTC, compatibles con una lectura inicial y una de reemplazo. En WSL se observó una actualización visible sin bucle. No se contó el número exacto de llamadas internas de la interfaz WSL.

**Reescritura continua.** Con 65 líneas a intervalos de 200 ms, Windows y /mnt/c se detuvieron en el aviso manual. En Debian el refresco pudo completarse entre dos escrituras. Mostró hasta `loop3` mientras el archivo llegó a `loop32` al volver a consultarlo. No apareció el aviso manual a ese ritmo. Repetí con 250 escrituras a 15 ms y entonces sí apareció. No observé avisos sucesivos sin fin. No se midió consumo de CPU.

```text
a.txt keeps changing on disk. Use Refresh (F5) when it settles.
The selected changes no longer match; refresh and review them again before staging or unstaging
```

## 5. Coste observado con 200 MiB

| Entorno | F5 hasta Refreshed | Stage all hasta Staged 4 files |
|---|---:|---:|
| Windows nativo, NTFS | 2,299 s | 3,279 s |
| Debian, /home | 0,419 s | 0,815 s |
| Debian, /mnt/c | 5,486 s | 7,588 s |

Una ejecución por entorno, en la enlazada, con el acordeón plegado. Dos binarios nuevos de 100 MiB con patrones repetitivos, junto a `a.txt` ya preparado y `new.txt` sin rastrear. En Debian los binarios tenían más de dos segundos antes de F5. Medido desde la entrada hasta observar el mensaje y el control habilitado (consultando accesibilidad cada 160 ms). Incluye Git, interfaz y WSL; no aísla el hash. Posible caché caliente; contenido muy compresible. En los tres casos los SHA-256 de los dos blobs preparados coincidieron con los archivos de trabajo (big1.bin `85cfd15d1a8e916b91952ae1c345f9d43f8ce2b61635fbceca25af51e2a7d8a9`, big2.bin `12e391fbae319c036bda7343fa81bd3582d7600d50be942832366157f05ba4d5`). No se alteró la worktree principal.

## 6. Pendientes y límites

- G8 sigue abierto para la reapertura de diffs en caché. A 200 ms, Debian no quedó en F5 manual. No se aisló el número de refrescos internos en la interfaz WSL.
- Pendiente el symlink roto con Git nativo de Windows por WinError 1314. No se probó el bloqueo exclusivo cruzado en /mnt/c.
- La medición de rendimiento no establece variabilidad, coste incremental frente a un repositorio vacío ni tiempo de hash aislado.
- D6 y D7 siguieron vigentes. No se habilitaron Stash, Discard ni Undo. No se verificaron recuperación, watcher ni instalador de distribución en esta ronda.

## Anexo · Evidencia de índice y bytes (prefijos SHA-256 de 12 caracteres; antes → después; "=" repite)

### Windows nativo
| Acción | Archivo | Archivo | Índice | Git | Otra worktree |
|---|---|---|---|---|---|
| G1 rechazo | a.txt | abc6e5d51698 → = | 1dd1ebd0a1ef → = | Sin cambio | Intacta |
| G1 revisado | a.txt | abc6e5d51698 → = | 1dd1ebd0a1ef → f006ae6cdddd | Blob = archivo | Intacta |
| G2 principal | a.txt | 15400c0f64d3 → = | 317a84ed3903 → = | Sin cambio | Intacta |
| G2 enlazada | a.txt | 58e006865bf6 → = | b27d1954aeb9 → = | Sin cambio | Intacta |
| G3 con edición | a.txt | eff3e7da4c45 → = | 317a84ed3903 → = | Sin cambio | Intacta |
| G3 sin edición | a.txt | eff3e7da4c45 → = | 317a84ed3903 → c922a874a267 | Blob = archivo | Intacta |
| G4 | a.txt | 05ec5fe22fec → = | 317a84ed3903 → = | Sin cambio | Intacta |
| G5 archivo | new.txt | 81ef383564fe → = | 317a84ed3903 → = | Sin cambio | Intacta |
| G5 lote | new.txt | 90df1994f81a → = | 317a84ed3903 → = | Sin cambio | Intacta |
| G6 archivo | a.txt | 05ec5fe22fec → bloqueado | 317a84ed3903 → = | Sin cambio | Intacta |
| G6 lote | a.txt | bloqueado → bloqueado | 317a84ed3903 → = | Sin cambio | Intacta |
| G6 otro archivo | new.txt | 90df1994f81a → = | 317a84ed3903 → 05d9ffbda60f | Blob = archivo | Intacta |
| G6 liberado | a.txt | 05ec5fe22fec → = | 05d9ffbda60f → 84db65458639 | Blob = archivo | Intacta |
| G7 espera | a.txt | 96c32fccb0dd → = | b27d1954aeb9 → 4817a14d0bb1 | Blob = archivo | Intacta |
| G7 anidado | a.txt | 05ec5fe22fec → = | 84db65458639 → eba737a9e832 | Gitlink 160000 | Intacta |
| G7 sin commits | a.txt | 05ec5fe22fec → = | eba737a9e832 → = | Sin cambio | Intacta |
| G8 reapertura | a.txt | b586344cb98a → = | b27d1954aeb9 → = | Sin cambio | Intacta |
| G8 primera lectura | a.txt | dd6ba676186a → = | b27d1954aeb9 → = | Sin cambio | Intacta |
| 200 MiB | big1.bin | 85cfd15d1a8e → = | 4817a14d0bb1 → 2e3a617359b3 | Blob = archivo | Intacta |
| 200 MiB | big2.bin | 12e391fbae31 → = | 4817a14d0bb1 → 2e3a617359b3 | Blob = archivo | Intacta |

G1 tras revisar (`git diff --cached`, bajas omitidas): `index 1631607..721129e`, `@@ -1,24 +1,2 @@`, `+initial`, `+G1`. G3: blob de a.txt `163160758bae078b4a26b14d07bbe717ccf6dacf` → `036b01c6ec22e6a78e0a2da8ddce96aeb8e46016`. G7: `160000 3c28163d61a5dd94772665a32e7abc0f5c981c65 0	inside`.

### Debian en /home
| Acción | Archivo | Archivo | Índice | Git | Otra worktree |
|---|---|---|---|---|---|
| G1 rechazo | a.txt | abc6e5d51698 → = | f8ed973876fe → = | Sin cambio | Intacta |
| G1 revisado | a.txt | abc6e5d51698 → = | f8ed973876fe → ad39e4caca98 | Blob = archivo | Intacta |
| G2 principal | a.txt | 15400c0f64d3 → = | 0b64364202cb → = | Sin cambio | Intacta |
| G2 enlazada | a.txt | 58e006865bf6 → = | 066c9bf0faee → = | Sin cambio | Intacta |
| G3 con edición | a.txt | eff3e7da4c45 → = | 0b64364202cb → = | Sin cambio | Intacta |
| G3 sin edición | a.txt | eff3e7da4c45 → = | 0b64364202cb → 0805af21ebd2 | Blob = archivo | Intacta |
| G4 | a.txt | 05ec5fe22fec → = | 0b64364202cb → = | Sin cambio | Intacta |
| G5 archivo | new.txt | 81ef383564fe → = | 0b64364202cb → = | Sin cambio | Intacta |
| G5 lote | new.txt | 90df1994f81a → = | 0b64364202cb → = | Sin cambio | Intacta |
| G7 espera | a.txt | 52ff17d078cd → = | 066c9bf0faee → e93ba7533cc2 | Blob = archivo | Intacta |
| G7 anidado | a.txt | 05ec5fe22fec → = | 0b64364202cb → 85e436ab0874 | Gitlink 160000 | Intacta |
| G7 sin commits | a.txt | 05ec5fe22fec → = | 85e436ab0874 → = | Sin cambio | Intacta |
| G8 reapertura | a.txt | b586344cb98a → = | 066c9bf0faee → = | Sin cambio | Intacta |
| G8 primera lectura | a.txt | dd6ba676186a → = | 066c9bf0faee → = | Sin cambio | Intacta |
| 200 MiB | big1.bin | 85cfd15d1a8e → = | e93ba7533cc2 → 562faa441552 | Blob = archivo | Intacta |
| 200 MiB | big2.bin | 12e391fbae31 → = | e93ba7533cc2 → 562faa441552 | Blob = archivo | Intacta |

G1 tras revisar: igual que Windows (`index 1631607..721129e`). G3: `163160758b…` → `036b01c6ec22e6a78e0a2da8ddce96aeb8e46016`. G7: `160000 d6518123ec6895bcb38e82345e65fcd1dabe7fbf 0	inside`.

### Debian en /mnt/c
| Acción | Archivo | Archivo | Índice | Git | Otra worktree |
|---|---|---|---|---|---|
| G1 rechazo | a.txt | bf83d10978d8 → = | 506a0c1c8e62 → = | Sin cambio | Intacta |
| G1 revisado | a.txt | bf83d10978d8 → = | 506a0c1c8e62 → 5476953867f5 | Blob = archivo | Intacta |
| G2 principal | a.txt | 86f7ca8a94bc → = | 544e14b470bc → = | Sin cambio | Intacta |
| G2 enlazada | a.txt | 58e006865bf6 → = | 53856f91006b → = | Sin cambio | Intacta |
| G3 con edición | a.txt | 1faba05752f8 → = | 544e14b470bc → = | Sin cambio | Intacta |
| G3 sin edición | a.txt | 1faba05752f8 → = | 544e14b470bc → 3e175c4be23d | Blob = archivo | Intacta |
| G4 mtime impreciso | a.txt | 713c7144b767 → = | 544e14b470bc → = | Sin cambio | Intacta |
| G4 repetición | a.txt | fcb3a76900db → = | 544e14b470bc → = | Sin cambio | Intacta |
| G5 archivo | new.txt | 81ef383564fe → = | 544e14b470bc → = | Sin cambio | Intacta |
| G5 lote | new.txt | 90df1994f81a → = | 544e14b470bc → = | Sin cambio | Intacta |
| G7 espera | a.txt | f05e2446f7e7 → = | 53856f91006b → 67a70db1ee8a | Blob = archivo | Intacta |
| G7 anidado | a.txt | fcb3a76900db → = | b0346699798b → 51772a1ab614 | Gitlink 160000 | Intacta |
| G7 sin commits | a.txt | fcb3a76900db → = | 51772a1ab614 → = | Sin cambio | Intacta |
| G8 reapertura | a.txt | 5a0672fb25d2 → = | 506a0c1c8e62 → = | Sin cambio | Intacta |
| G8 primera lectura | a.txt | 7fd9eac04c8e → = | 53856f91006b → = | Sin cambio | Intacta |
| 200 MiB | big1.bin | 85cfd15d1a8e → = | 67a70db1ee8a → 36da6fffe038 | Blob = archivo | Intacta |
| 200 MiB | big2.bin | 12e391fbae31 → = | 67a70db1ee8a → 36da6fffe038 | Blob = archivo | Intacta |

G1 tras revisar: `index 1631607..0f251c9`, `@@ -1,24 +1,3 @@`, `+initial`, `+G8`, `+G1`. G3: `163160758b…` → `f5af3e6df65d32ab6f6e3e6d95eb50f76790f9fd`. G7: `120000 38a304b3610d5e535d53584be19fa76e898d29f7 0	dangling`, `160000 d6518123ec6895bcb38e82345e65fcd1dabe7fbf 0	inside`, `160000 d6518123ec6895bcb38e82345e65fcd1dabe7fbf 0	sub`.
