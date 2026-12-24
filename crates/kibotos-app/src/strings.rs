//! All user-visible text. The UI is in Spanish; to add a language, copy the
//! `es` module, translate it, and select it in `t()`.

use kibotos_core::{Error, LimitKind};

pub mod es {
    pub const APP_NAME: &str = "Kibotós";

    pub const MENU_FILE: &str = "&Archivo";
    pub const MENU_OPEN: &str = "&Abrir...\tCtrl+O";
    pub const MENU_EXTRACT: &str = "&Extraer...\tCtrl+E";
    pub const MENU_COMPRESS: &str = "&Comprimir...\tCtrl+N";
    pub const MENU_EXIT: &str = "&Salir";
    pub const MENU_TOOLS: &str = "&Herramientas";
    pub const MENU_INTEGRATE: &str = "&Integrar con Windows";
    pub const MENU_UNINTEGRATE: &str = "&Quitar integración";
    pub const MENU_INSTALL: &str = "Instalar en este &equipo...";
    pub const MENU_HELP: &str = "Ay&uda";
    pub const MENU_CHECK_UPDATES: &str = "&Buscar actualizaciones...";
    pub const MENU_AUTO_UPDATES: &str = "A&visar de versiones nuevas";
    pub const MENU_ABOUT: &str = "&Acerca de Kibotós";

    pub const COL_NAME: &str = "Nombre";
    pub const COL_SIZE: &str = "Tamaño";
    pub const COL_PACKED: &str = "Comprimido";
    pub const COL_MODIFIED: &str = "Modificado";
    pub const COL_CRC: &str = "CRC32";

    pub const UP_ROW: &str = "..";
    pub const FILTER_CUE: &str = "Filtrar en todo el archivo (Ctrl+F)";
    pub const FILTER_CUE_FOLDER: &str = "Filtrar en esta carpeta (Ctrl+F)";
    pub const COL_TYPE: &str = "Tipo";
    pub const COMPUTER: &str = "Este equipo";
    pub const KNOWN_FOLDER: &str = "Carpeta";
    pub const TYPE_ARCHIVE: &str = "Archivo comprimido";
    pub const FOLDER_ERROR_TITLE: &str = "No se pudo abrir la carpeta";

    pub const STATUS_READY: &str = "Arrastra un archivo comprimido aquí o pulsa Ctrl+O para abrirlo.";
    pub const STATUS_OPENING: &str = "Abriendo...";
    pub const STATUS_READING: &str = "Leyendo la carpeta... (Esc para cancelar)";

    pub const OPEN_TITLE: &str = "Abrir archivo comprimido";
    pub const FILTER_ARCHIVES: &str = "Archivos comprimidos";
    pub const FILTER_ALL: &str = "Todos los archivos";

    pub const ERROR_TITLE: &str = "No se pudo abrir el archivo";
    pub const CRASH_TITLE: &str = "Kibotós debe cerrarse";
    pub const ABOUT_TITLE: &str = "Acerca de Kibotós";
    pub const ABOUT_TAGLINE: &str = "Gestor de archivos comprimidos rápido y ligero.";
    pub const SIGNATURE: &str = "byarcy 2026";

    pub const OK: &str = "Aceptar";
    pub const CANCEL: &str = "Cancelar";

    pub const PICK_DEST_TITLE: &str = "Elige la carpeta de destino";
    pub const PICK_DEST_OK: &str = "Extraer aquí";

    pub const PROGRESS_EXTRACTING: &str = "Extrayendo";
    pub const PROGRESS_PREPARING: &str = "Preparando...";
    pub const PROGRESS_CANCELLING: &str = "Cancelando...";
    pub const PROGRESS_PAUSED: &str = "En pausa";

    // Safeguards: cancelling, closing and shutting down mid-job
    pub const CANCEL_EXTRACT_MAIN: &str = "¿Cancelar la extracción?";
    pub const CANCEL_EXTRACT_TEXT: &str = "Lo que ya se extrajo se conserva por ahora: después podrás borrarlo.";
    pub const CANCEL_CREATE_MAIN: &str = "¿Cancelar la compresión?";
    pub const CANCEL_CREATE_TEXT: &str = "El archivo comprimido a medio crear se borra; tus archivos no se tocan.";
    pub const CANCEL_UPDATE_MAIN: &str = "¿Cancelar los cambios?";
    pub const CANCEL_UPDATE_TEXT: &str = "El archivo comprimido queda como estaba.";
    pub const CANCEL_OTHER_MAIN: &str = "¿Cancelar?";
    pub const CANCEL_YES: &str = "Sí, &cancelar";
    pub const KEEP_WORKING: &str = "&Seguir trabajando";
    pub const CLOSE_BUSY_TITLE: &str = "Kibotós está trabajando";
    pub const CLOSE_BUSY_TEXT: &str = "Si cierras ahora, la extracción se cancela y quedan archivos a medias (podrás borrarlos).";
    pub const CLOSE_WHEN_DONE: &str = "Cerrar al &terminar";
    pub const CANCEL_AND_CLOSE: &str = "&Cancelar y cerrar";
    pub const UNDO_TITLE: &str = "Extracción cancelada";
    pub const UNDO_TITLE_ERROR: &str = "Extracción interrumpida";
    pub const UNDO_DELETE: &str = "&Borrar lo extraído";
    pub const UNDO_KEEP: &str = "&Conservar";
    pub const UNDO_DONE: &str = "Extracción cancelada; se borró lo extraído.";
    pub const UNDO_DONE_ERROR: &str = "La extracción falló; se borró lo extraído.";
    pub const SHUTDOWN_REASON: &str = "Kibotós está trabajando con un archivo comprimido. Espera a que termine o cancélalo para no dejar archivos a medias.";
    pub const PAUSE: &str = "&Pausar";
    pub const RESUME: &str = "&Reanudar";

    pub const PASSWORD_TITLE: &str = "Contraseña";
    pub const PASSWORD_PROMPT: &str = "está protegido con contraseña. Escríbela para continuar:";
    pub const PASSWORD_WRONG: &str = "La contraseña no es correcta. Inténtalo de nuevo:";

    pub const CONFLICT_TITLE: &str = "El archivo ya existe";
    pub const CONFLICT_REPLACE: &str = "&Reemplazar";
    pub const CONFLICT_SKIP: &str = "&Omitir";
    pub const CONFLICT_ALL: &str = "Hacer lo mismo con los demás conflictos";
    pub const CONFLICT_EXISTING: &str = "Existente:";
    pub const CONFLICT_NEW: &str = "Nuevo:";

    pub const PROGRESS_OPENING: &str = "Abriendo";
    pub const OPEN_FAILED: &str = "No se pudo abrir el archivo";
    pub const MODIFIED_TITLE: &str = "Archivos modificados";
    pub const MODIFIED_MAIN: &str = "Modificaste archivos abiertos desde el comprimido";
    pub const MODIFIED_TEXT: &str = "Este comprimido no se puede modificar. Puedes guardar una copia de cada archivo junto al comprimido.";
    pub const SAVE_COPIES: &str = "&Guardar copias";
    pub const DISCARD: &str = "&Descartar cambios";
    pub const MODIFIED_SUFFIX: &str = "modificado";
    pub const COPIES_SAVED: &str = "Copias guardadas";
    pub const COPY_FAILED: &str = "No se pudo guardar la copia de";

    pub const CLI_USAGE: &str = "Uso:\n\n  kibotos.exe [archivo]\n      Abre el archivo comprimido.\n\n  kibotos.exe --extract-here archivo...\n      Extrae junto al archivo (en una carpeta con su nombre si tiene varios elementos sueltos).\n\n  kibotos.exe --extract-to-folder archivo...\n      Extrae en una carpeta con el nombre del archivo.\n\n  kibotos.exe --extract-dialog archivo...\n      Pregunta dónde extraer.\n\n  kibotos.exe --integrate | --unintegrate\n      Añade o quita el menú contextual y la opción «Abrir con» (solo para tu usuario).\n\n  kibotos.exe --compress-zip | --compress-7z | --compress-dialog elemento...\n      Comprime los archivos y carpetas en un ZIP o un 7z junto a ellos, o pregunta cómo.\n\n  kibotos.exe --install | --uninstall [--quiet]\n      Instala Kibotós para tu usuario, o lo desinstala.";

    // Windows integration (registry labels and messages)
    pub const REG_TYPE_NAME: &str = "Archivo comprimido";
    pub const REG_OPEN: &str = "Abrir con Kibotós";
    pub const REG_EXTRACT_HERE: &str = "Extraer aquí";
    pub const REG_EXTRACT_FOLDER: &str = "Extraer en carpeta";
    pub const REG_EXTRACT_DIALOG: &str = "Extraer ficheros...";
    pub const REG_COMPRESS_MENU: &str = "Comprimir con Kibotós";
    pub const REG_COMPRESS_ZIP: &str = "Comprimir en ZIP";
    pub const REG_COMPRESS_7Z: &str = "Comprimir en 7z";
    pub const REG_COMPRESS_DIALOG: &str = "Comprimir...";

    pub const PROGRESS_COMPRESSING: &str = "Comprimiendo";
    pub const CTX_COMPRESS_DIALOG: &str = "Co&mprimir...	Ctrl+N";
    pub const COMPRESS_TITLE: &str = "Comprimir";
    pub const COMPRESS_FILE: &str = "&Guardar como:";
    pub const COMPRESS_BROWSE: &str = "&Examinar...";
    pub const COMPRESS_FORMAT: &str = "&Formato:";
    pub const COMPRESS_LEVEL: &str = "&Nivel:";
    pub const LEVEL_STORE: &str = "Sin compresión";
    pub const LEVEL_FAST: &str = "Rápido";
    pub const LEVEL_NORMAL: &str = "Normal";
    pub const LEVEL_MAX: &str = "Máximo";
    pub const COMPRESS_PASSWORD: &str = "&Contraseña:";
    pub const COMPRESS_PASSWORD2: &str = "&Repetir:";
    pub const COMPRESS_ENCRYPT_NAMES: &str = "Cifrar también los n&ombres de los archivos";
    pub const COMPRESS_OK: &str = "Comprimir";
    pub const COMPRESS_NO_PASSWORD: &str = "Este formato no admite contraseña.";
    pub const COMPRESS_ZIP_ACCENTS: &str = "En ZIP, una contraseña con tildes o ñ puede no abrirse en otros programas; en 7z no hay ese problema.";
    pub const COMPRESS_MISMATCH: &str = "Las contraseñas no coinciden.";
    pub const COMPRESS_NO_NAME: &str = "Escribe el nombre del archivo que se va a crear.";
    pub const COMPRESS_ERROR_TITLE: &str = "No se pudo comprimir";
    pub const COMPRESS_DONE_TITLE: &str = "Compresión completada";
    pub const COMPRESS_SKIPPED_NOTE: &str = "Estos elementos no se añadieron:";
    pub const COMPRESS_SKIPPED_TITLE: &str = "Algunos elementos no se añadieron";
    pub const SKIP_LINK: &str = "es un enlace o una unión: no se sigue";
    pub const SAVE_ARCHIVE_TITLE: &str = "Guardar el archivo comprimido como";
    pub const REPLACE: &str = "&Reemplazar";
    pub const INTEGRATE_TITLE: &str = "Integración con Windows";
    pub const INTEGRATE_DONE: &str = "Kibotós se ha integrado con Windows para tu usuario (sin permisos de administrador).";
    pub const INTEGRATE_MENU: &str = "Clic derecho en un comprimido → «Kibotós». En Windows 11 está dentro de «Mostrar más opciones».";
    pub const INTEGRATE_DEFAULT: &str = "Para abrir los comprimidos con doble clic: clic derecho en uno → Abrir con → Elegir otra aplicación → Kibotós → Siempre. Windows no deja que un programa se ponga como predeterminado por su cuenta.";
    pub const INTEGRATE_PATH: &str = "Programa registrado (si lo mueves, vuelve a integrarlo):";
    pub const UNINTEGRATE_DONE: &str = "Se ha quitado la integración de Kibotós con Windows. Tu configuración se conserva.";
    pub const UNINTEGRATE_NOTE: &str = "Si lo habías elegido como programa predeterminado, Windows volverá a preguntar con qué abrir esos archivos.";
    pub const INTEGRATE_FAILED: &str = "No se pudo modificar el registro:";

    // Installing and updating
    pub const INSTALL_TITLE: &str = "Instalar Kibotós";
    pub const INSTALL_MAIN: &str = "¿Instalar Kibotós en este equipo?";
    pub const INSTALL_TEXT: &str = "Se copia a tu carpeta de programas, sin permisos de administrador. Aparece en el menú Inicio y en Configuración › Aplicaciones (desde donde se desinstala), y se añade al menú contextual del Explorador. Después puedes borrar este archivo.";
    pub const INSTALL_BUTTON: &str = "&Instalar";
    pub const UPDATE_INSTALLED_BUTTON: &str = "&Actualizar";
    pub const UPDATE_INSTALLED_TEXT: &str = "Se reemplaza la versión instalada; la configuración y la integración se conservan. Después puedes borrar este archivo.";
    pub const NEVER_ASK: &str = "No &volver a preguntar";
    pub const CHECK_UPDATES_BOX: &str = "Avisarme cuando haya una versión nueva (consulta GitHub una vez al día)";
    pub const INSTALL_FAILED: &str = "No se pudo instalar:";
    pub const UNINSTALL_TITLE: &str = "Desinstalar Kibotós";
    pub const UNINSTALL_MAIN: &str = "¿Desinstalar Kibotós?";
    pub const UNINSTALL_TEXT: &str = "Se quitan el programa, su acceso en el menú Inicio, el menú contextual, la opción «Abrir con» y la configuración. Tus archivos comprimidos no se tocan.";
    pub const UNINSTALL_BUTTON: &str = "&Desinstalar";
    pub const UNINSTALLED: &str = "Kibotós se desinstaló.";
    pub const UNINSTALL_FAILED: &str = "No se pudo desinstalar:";
    pub const NEW_VERSION_TITLE: &str = "Versión nueva de Kibotós";
    pub const NEW_VERSION_BUTTON: &str = "&Ver la versión nueva";
    pub const SKIP_VERSION_BUTTON: &str = "&Omitir esta versión";
    pub const PROGRESS_CHECKING: &str = "Buscando actualizaciones";
    pub const CHECK_NOT_FOUND: &str = "GitHub no muestra versiones publicadas de Kibotós (si el repositorio es privado, no se pueden consultar).";
    pub const CHECK_FAILED: &str = "No se pudo consultar GitHub:";

    // Context menu of the list
    pub const CTX_OPEN: &str = "&Abrir\tEnter";
    pub const CTX_OPEN_WITH: &str = "Abrir &con...";
    pub const CTX_EXTRACT: &str = "&Extraer...\tCtrl+E";
    pub const CTX_EXTRACT_ALL: &str = "&Extraer todo...\tCtrl+E";
    pub const CTX_EXTRACT_NEXT: &str = "Extraer &junto al comprimido";
    pub const CTX_LOCATE: &str = "&Mostrar en su carpeta\tCtrl+Enter";
    pub const CTX_COPY_PATH: &str = "Copiar &ruta";
    pub const CTX_PROPERTIES: &str = "&Propiedades\tAlt+Enter";
    pub const CTX_SHA256: &str = "Calcular &SHA-256";
    pub const CTX_RENAME: &str = "Cambiar &nombre\tF2";
    pub const CTX_DELETE: &str = "E&liminar\tSupr";
    pub const CTX_NEW_FOLDER: &str = "Nue&va carpeta\tCtrl+Mayús+N";

    // Changing an archive
    pub const NEW_FOLDER_NAME: &str = "Nueva carpeta";
    pub const PROGRESS_UPDATING: &str = "Actualizando";
    pub const PROGRESS_HASHING: &str = "Calculando SHA-256 de";
    pub const DELETE_TITLE: &str = "Eliminar del comprimido";
    pub const DELETE_TEXT: &str = "Se quitarán del archivo comprimido. No se puede deshacer.";
    pub const DELETE_BUTTON: &str = "&Eliminar";
    pub const ADD_TITLE: &str = "Añadir al comprimido";
    pub const ADD_BUTTON: &str = "&Añadir";
    pub const ADD_OPEN_BUTTON: &str = "A&brir este archivo";
    pub const UPDATE_ERROR_TITLE: &str = "No se pudo modificar el comprimido";
    pub const READ_ONLY_TITLE: &str = "Comprimido de solo lectura";
    pub const READ_ONLY_RAR: &str = "Los archivos RAR solo se pueden leer: la licencia de unRAR no permite crearlos ni modificarlos.";
    pub const READ_ONLY_SPLIT: &str = "Los comprimidos divididos en partes solo se pueden leer.";
    pub const READ_ONLY_ATTRIBUTE: &str = "El archivo está marcado como de solo lectura.";
    pub const RENAME_TITLE: &str = "Cambiar nombre";
    pub const RENAME_INVALID: &str = "El nombre no puede estar vacío, ser «.» o «..», terminar en punto o espacio, ni contener \\ / : * ? \" < > |";
    pub const RENAME_RESERVED: &str = "Windows reserva ese nombre para dispositivos (CON, PRN, AUX, NUL, COM1...).";
    pub const EDITED_TITLE: &str = "Archivo modificado";
    pub const UPDATE_ARCHIVE_BUTTON: &str = "&Actualizar el comprimido";
    pub const NOT_NOW: &str = "Ahora &no";
    pub const SHA_TITLE: &str = "SHA-256";
    pub const COPY_BUTTON: &str = "&Copiar";
    pub const CLOSE_BUTTON: &str = "C&errar";
    pub const STATUS_SHA_COPIED: &str = "SHA-256 copiado al portapapeles.";
    pub const SHA_NOTHING: &str = "La selección no contiene archivos.";
    pub const CTX_OPEN_ARCHIVE: &str = "&Abrir en Kibotós	Enter";
    pub const CTX_EXTRACT_HERE: &str = "Extraer a&quí";
    pub const CTX_EXTRACT_EACH: &str = "Extraer cada uno en una carpeta con su &nombre";
    pub const CTX_SHOW_IN_EXPLORER: &str = "Mostrar en el E&xplorador";
    pub const CTX_REFRESH: &str = "Ac&tualizar	F5";
    pub const STATUS_PATH_COPIED: &str = "Ruta copiada al portapapeles.";

    // Properties
    pub const PROP_TITLE: &str = "Propiedades";
    pub const PROP_NAME: &str = "Nombre:";
    pub const PROP_LOCATION: &str = "Ubicación:";
    pub const PROP_TYPE: &str = "Tipo:";
    pub const PROP_FOLDER: &str = "Carpeta";
    pub const PROP_FILE: &str = "Archivo";
    pub const PROP_LINK: &str = "Enlace simbólico";
    pub const PROP_CONTAINS: &str = "Contiene:";
    pub const PROP_SIZE: &str = "Tamaño:";
    pub const PROP_PACKED: &str = "Comprimido:";
    pub const PROP_MODIFIED: &str = "Modificado:";
    pub const PROP_ENCRYPTED: &str = "Cifrado:";
    pub const PROP_SELECTION: &str = "Selección:";
    pub const PROP_UNKNOWN: &str = "desconocido";
    pub const YES: &str = "Sí";
    pub const NO: &str = "No";

    pub const EXTRACT_ERROR_TITLE: &str = "No se pudo extraer";
    pub const EXTRACT_CANCELLED: &str = "Extracción cancelada.";
    pub const BLOCKED_TITLE: &str = "Elementos omitidos por seguridad";
    pub const BLOCKED_INTRO: &str = "Estos elementos no se extrajeron porque podrían escribir fuera de la carpeta de destino o no son archivos normales:";
    pub const BLOCKED_MORE: &str = "y otros";
    pub const REASON_TRAVERSAL: &str = "sale de la carpeta (..)";
    pub const REASON_ABSOLUTE: &str = "ruta absoluta";
    pub const REASON_RESERVED: &str = "nombre reservado de Windows";
    pub const REASON_TOO_LONG: &str = "nombre o ruta demasiado larga para Windows";
    pub const REASON_EMPTY: &str = "nombre vacío";
    pub const REASON_LINK: &str = "enlace simbólico";

    pub const ERR_UNKNOWN_FORMAT: &str = "El archivo no es un formato comprimido compatible.";
    pub const ERR_CORRUPT: &str = "El archivo está dañado o incompleto.";
    pub const ERR_PASSWORD_REQUIRED: &str = "El archivo está protegido con contraseña.";
    pub const ERR_WRONG_PASSWORD: &str = "La contraseña no es correcta.";
    pub const ERR_MISSING_VOLUME: &str = "Falta un volumen del archivo:";
    pub const ERR_UNSUPPORTED: &str = "El archivo usa una función no compatible:";
    pub const ERR_IO: &str = "No se pudo leer el archivo:";
    pub const ERR_LIMIT_TOTAL: &str = "La extracción supera el tamaño máximo permitido.";
    pub const ERR_LIMIT_RATIO: &str =
        "La extracción se detuvo: el contenido crece de forma anómala (posible bomba de descompresión).";
    pub const ERR_LIMIT_ENTRY: &str = "Un elemento contiene más datos de los que declara su cabecera.";
    pub const ERR_CANCELLED: &str = "Operación cancelada.";
}

pub use es as t;

/// Formats an integer with Spanish thousands separators: 1234567 -> "1.234.567".
pub fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

pub fn items_summary(files: usize, dirs: usize) -> String {
    let f = if files == 1 { "archivo".to_string() } else { "archivos".to_string() };
    let d = if dirs == 1 { "carpeta".to_string() } else { "carpetas".to_string() };
    format!("{} {f}, {} {d}", number(files as u64), number(dirs as u64))
}

pub fn folder_items(n: usize) -> String {
    if n == 1 { "1 elemento".into() } else { format!("{} elementos", number(n as u64)) }
}

pub fn matches(n: usize, query: &str) -> String {
    let word = if n == 1 { "coincidencia" } else { "coincidencias" };
    format!("{} {word} de «{query}»", number(n as u64))
}

/// "12,3 MB" style sizes for progress and summaries.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} bytes");
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{:.1} {}", v, UNITS[u]).replace('.', ",")
}

pub fn progress_detail(files_done: u64, files_total: u64, bytes_done: u64, bytes_total: u64, rate: f64) -> String {
    format!(
        "{} de {} elementos  ·  {} de {}  ·  {}/s",
        number(files_done),
        number(files_total),
        bytes(bytes_done),
        bytes(bytes_total),
        bytes(rate as u64)
    )
}

/// "0:07", "12:34", "1:02:03".
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "Tiempo transcurrido: 0:12  ·  Tiempo restante: 0:34"; the estimate is
/// left out until there is enough progress to make one.
pub fn progress_times(elapsed: u64, remaining: Option<u64>) -> String {
    let mut s = format!("Tiempo transcurrido: {}", clock(elapsed));
    s.push_str("  ·  Tiempo restante: ");
    match remaining {
        Some(r) => s.push_str(&clock(r)),
        None => s.push_str("calculando..."),
    }
    s
}

pub fn extracted(files: u64, total: u64, secs: f64, dest: &str) -> String {
    let f = if files == 1 { "archivo" } else { "archivos" };
    let secs = format!("{secs:.1}").replace('.', ",");
    format!("Extraídos {} {f} ({}) en {secs} s  →  {dest}", number(files), bytes(total))
}

/// "12,3 MB (12.912.345 bytes)"; exact bytes are useful in properties.
pub fn bytes_exact(n: u64) -> String {
    if n < 1024 { format!("{} bytes", number(n)) } else { format!("{} ({} bytes)", bytes(n), number(n)) }
}

/// "35 %" of the original size.
pub fn ratio(packed: u64, size: u64) -> String {
    if size == 0 { String::new() } else { format!("  ·  {} %", (packed as f64 * 100.0 / size as f64).round() as u64) }
}

pub fn selection_count(n: usize) -> String {
    if n == 1 { "1 elemento".into() } else { format!("{} elementos seleccionados", number(n as u64)) }
}

pub fn compress_to(name: &str) -> String {
    format!("Comprimir en \"{name}\"")
}

pub fn compress_exists(name: &str) -> String {
    format!("«{name}» ya existe. ¿Quieres reemplazarlo?")
}

pub fn compressed(name: &str, files: u64, bytes_in: u64, bytes_out: u64, secs: f64) -> String {
    let f = if files == 1 { "archivo" } else { "archivos" };
    let secs = format!("{secs:.1}").replace('.', ",");
    format!("Creado «{name}»: {} {f}, {} → {} en {secs} s", number(files), bytes(bytes_in), bytes(bytes_out))
}

/// The message shown when an archive has been created.
pub fn compress_done(name: &str, files: u64, bytes_in: u64, bytes_out: u64, secs: f64) -> String {
    let f = if files == 1 { "archivo" } else { "archivos" };
    let pct = if bytes_in == 0 { String::new() } else { format!(" ({} %)", (bytes_out as f64 * 100.0 / bytes_in as f64).round() as u64) };
    let secs = format!("{secs:.1}").replace('.', ",");
    format!("Se creó «{name}».

{} {f}  ·  {} → {}{pct}
Tiempo: {secs} s", number(files), bytes(bytes_in), bytes(bytes_out))
}

pub fn skipped_list(items: &[(std::path::PathBuf, kibotos_core::SkipCause)]) -> String {
    let mut s = String::new();
    for (path, why) in items.iter().take(12) {
        let why = match why {
            kibotos_core::SkipCause::Link => t::SKIP_LINK.to_string(),
            kibotos_core::SkipCause::Unreadable(e) => e.clone(),
        };
        s.push_str(&format!("• {}\n   {why}\n", path.display()));
    }
    if items.len() > 12 {
        s.push_str(&format!("… y {} más.", number((items.len() - 12) as u64)));
    }
    s
}

pub fn extract_to_folder(name: &str) -> String {
    format!("Extraer a \"{name}\"")
}

/// "120,3 GB libres" for a drive.
pub fn drive_free(free: u64) -> String {
    format!("{} libres", bytes(free))
}

pub fn opened(name: &str) -> String {
    format!("Abierto «{name}»")
}

pub fn integrated(exe: &str) -> String {
    format!("{}\n\n•  {}\n\n•  {}\n\n{}\n{exe}", t::INTEGRATE_DONE, t::INTEGRATE_MENU, t::INTEGRATE_DEFAULT, t::INTEGRATE_PATH)
}

pub fn unintegrated() -> String {
    format!("{}\n\n{}", t::UNINTEGRATE_DONE, t::UNINTEGRATE_NOTE)
}

pub fn update_installed_main(installed: &str) -> String {
    format!("¿Actualizar Kibotós {installed} a {}?", env!("CARGO_PKG_VERSION"))
}

pub fn installed_done(dir: &str) -> String {
    format!(
        "Kibotós {} está instalado en:\n{dir}\n\n•  Ábrelo desde el menú Inicio, o con clic derecho en un comprimido → «Kibotós» (en Windows 11, dentro de «Mostrar más opciones»).\n\n•  {}\n\nYa puedes borrar el archivo que descargaste.",
        env!("CARGO_PKG_VERSION"),
        t::INTEGRATE_DEFAULT
    )
}

pub fn new_version_main(tag: &str) -> String {
    format!("Hay una versión nueva: {tag}")
}

pub fn new_version_text() -> String {
    format!("Tienes la {}. En su página están las novedades y el archivo para descargar.", env!("CARGO_PKG_VERSION"))
}

pub fn up_to_date() -> String {
    format!("Tienes la última versión ({}).", env!("CARGO_PKG_VERSION"))
}

pub fn conflict_question(name: &str) -> String {
    format!("Ya existe «{name}» en la carpeta de destino.")
}

pub fn password_prompt(archive: &str, wrong: bool) -> String {
    if wrong { t::PASSWORD_WRONG.to_string() } else { format!("«{archive}» {}", t::PASSWORD_PROMPT) }
}

pub fn blocked_reason(r: &kibotos_core::SkipReason) -> &'static str {
    use kibotos_core::{SkipReason, UnsafeReason};
    match r {
        SkipReason::Unsafe(UnsafeReason::Traversal) => t::REASON_TRAVERSAL,
        SkipReason::Unsafe(UnsafeReason::Absolute) => t::REASON_ABSOLUTE,
        SkipReason::Unsafe(UnsafeReason::ReservedName) => t::REASON_RESERVED,
        SkipReason::Unsafe(UnsafeReason::Empty) => t::REASON_EMPTY,
        SkipReason::Unsafe(UnsafeReason::TooLong) => t::REASON_TOO_LONG,
        SkipReason::Link => t::REASON_LINK,
        SkipReason::Exists => "",
    }
}

pub fn opened_in(format: &str, entries: usize, ms: f64) -> String {
    format!("{format} · {} · abierto en {ms:.0} ms", folder_items(entries))
}

pub fn version() -> String {
    let v = env!("CARGO_PKG_VERSION");
    match v.strip_suffix(".0") {
        Some(short) => format!("v{short}"),
        None => format!("v{v}"),
    }
}

pub fn about_text() -> String {
    format!("{} {}\n{}\n\n{}", t::APP_NAME, version(), t::ABOUT_TAGLINE, t::SIGNATURE)
}

/// User-facing message for a core error.
/// Shown just before an internal error closes the program.
pub fn crash_message(what: &str, log: &str) -> String {
    format!("Se produjo un error interno y Kibotós se cerrará.

{what}

Los detalles se guardaron en:
{log}")
}

/// "¿Eliminar «a.txt» de «x.zip»?" / "¿Eliminar 3 elementos de «x.zip»?"
pub fn delete_main(count: usize, single: Option<&str>, archive: &str) -> String {
    match single {
        Some(name) => format!("¿Eliminar «{name}» de «{archive}»?"),
        None => format!("¿Eliminar {} elementos de «{archive}»?", number(count as u64)),
    }
}

/// "¿Añadir «fotos» a «docs» en «x.zip»?" (the root is the archive itself).
pub fn add_main(count: usize, single: Option<&str>, folder: &str, archive: &str) -> String {
    let what = match single {
        Some(name) => format!("«{name}»"),
        None => format!("{} elementos", number(count as u64)),
    };
    if folder.is_empty() { format!("¿Añadir {what} a «{archive}»?") } else { format!("¿Añadir {what} a «{folder}» en «{archive}»?") }
}

pub fn add_replaces(n: usize) -> String {
    if n == 1 {
        "Ya hay un elemento con el mismo nombre: se reemplazará.".into()
    } else {
        format!("Ya hay {} elementos con el mismo nombre: se reemplazarán.", number(n as u64))
    }
}

pub fn read_only_format(format: &str) -> String {
    format!("Kibotós puede leer archivos {format}, pero no modificarlos.")
}

pub fn rename_exists(name: &str) -> String {
    format!("Ya hay un elemento llamado «{name}» en esta carpeta.")
}

pub fn edited_main(name: &str) -> String {
    format!("«{name}» se modificó")
}

pub fn edited_text(archive: &str) -> String {
    format!("¿Guardar los cambios dentro de «{archive}»? El comprimido se actualizará con la nueva versión del archivo.")
}

/// Status line after a change: "Comprimido actualizado en 0,4 s".
pub fn updated(secs: f64) -> String {
    format!("Comprimido actualizado en {} s", format!("{secs:.1}").replace('.', ","))
}

/// "Se está extrayendo «x.zip»." for the close question.
pub fn close_busy_main(archive: &str) -> String {
    format!("Se está extrayendo «{archive}».")
}

pub fn undo_main(files: usize, cancelled: bool) -> String {
    let before = if cancelled { "antes de cancelar" } else { "antes del error" };
    if files == 1 { format!("Se extrajo 1 archivo {before}") } else { format!("Se extrajeron {} archivos {before}", number(files as u64)) }
}

pub fn undo_text(dest: &str) -> String {
    format!("Están en «{dest}». Puedes borrarlos: solo se borra lo que creó esta extracción; los archivos que ya estaban no se tocan.")
}

pub fn undo_failed(n: usize) -> String {
    format!("No se pudieron borrar {} archivos (quizá están abiertos en otro programa).", number(n as u64))
}

pub fn error_message(e: &Error) -> String {
    match e {
        Error::UnknownFormat => t::ERR_UNKNOWN_FORMAT.into(),
        Error::Corrupt(d) => format!("{}\n\n{d}", t::ERR_CORRUPT),
        Error::PasswordRequired => t::ERR_PASSWORD_REQUIRED.into(),
        Error::WrongPassword => t::ERR_WRONG_PASSWORD.into(),
        Error::MissingVolume(v) => format!("{} {v}", t::ERR_MISSING_VOLUME),
        Error::Unsupported(d) => format!("{} {d}", t::ERR_UNSUPPORTED),
        Error::Io(e) => format!("{} {e}", t::ERR_IO),
        Error::LimitExceeded(LimitKind::TotalSize) => t::ERR_LIMIT_TOTAL.into(),
        Error::LimitExceeded(LimitKind::Ratio) => t::ERR_LIMIT_RATIO.into(),
        Error::LimitExceeded(LimitKind::EntrySize) => t::ERR_LIMIT_ENTRY.into(),
        Error::Cancelled => t::ERR_CANCELLED.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        assert_eq!(clock(7), "0:07");
        assert_eq!(clock(754), "12:34");
        assert_eq!(clock(3723), "1:02:03");
        assert!(progress_times(5, None).ends_with("calculando..."));
    }

    #[test]
    fn numbers() {
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(1000), "1.000");
        assert_eq!(number(1234567), "1.234.567");
    }

    #[test]
    fn byte_sizes() {
        assert_eq!(bytes(512), "512 bytes");
        assert_eq!(bytes(1536), "1,5 KB");
        assert_eq!(bytes(5 * 1024 * 1024), "5,0 MB");
    }

    #[test]
    fn version_is_short() {
        assert!(version().starts_with("v0."));
    }
}
