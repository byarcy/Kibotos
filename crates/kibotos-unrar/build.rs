//! Builds unRAR as a static library, with the files, defines and exception
//! model of its own `UnRARDll.vcxproj`.

const FILES: &[&str] = &[
    "archive", "arcread", "blake2s", "cmddata", "consio", "crc", "crypt", "dll", "encname", "errhnd", "extinfo",
    "extract", "filcreat", "file", "filefn", "filestr", "find", "getbits", "global", "hash", "headers", "isnt",
    "largepage", "match", "motw", "options", "pathfn", "qopen", "rar", "rarvm", "rawread", "rdwrfn", "rijndael", "rs",
    "rs16", "scantree", "secpassword", "sha1", "sha256", "smallfn", "strfn", "strlist", "system", "threadpool",
    "timefn", "ui", "unicode", "unpack", "volume",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=vendor/unrar");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        // Fixed, so that debug builds are not slow with large archives.
        .opt_level(2)
        .debug(false)
        .warnings(false)
        .flag_if_supported("-EHsc")
        .flag_if_supported("-GR-")
        .define("RARDLL", None)
        .define("UNRAR", None)
        .define("SILENT", None)
        .files(FILES.iter().map(|f| format!("vendor/unrar/{f}.cpp")))
        .compile("unrar");
    // The registry and CryptoAPI, shell folders, and the power state.
    for lib in ["advapi32", "shell32", "powrprof"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
