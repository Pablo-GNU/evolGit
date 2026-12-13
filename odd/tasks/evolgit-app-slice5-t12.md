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
