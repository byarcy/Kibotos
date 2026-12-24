# kibotos-unrar

Builds and links the official unRAR library, used only to read RAR archives.

- Source: `vendor/unrar`, unRAR 7.30 (`unrarsrc-7.3.3.tar.gz` from <https://www.rarlab.com/rar_add.htm>, SHA-256 `d4221a218c58be33154e0aba4249b6f5eb022e9f72fa7ba3d61906f63be8c970`).
- License: `vendor/unrar/license.txt`. It forbids using this code to create RAR archives.

## Local changes

Both are marked with `Kibotos:` in the source.

- `global.hpp`: the error state is one per thread. unRAR shares it between all open archives, so a damaged archive in one task could make another task fail.
- `dll.cpp` (`RarErrorToDll`): a warning is not an error, as in versions before 7.30. Otherwise the last file of an archive cut inside its end mark is reported as damaged even if it is intact.

## Updating

unRAR has no package that brings its security fixes, so check <https://www.rarlab.com/rar_add.htm> for new versions. Replace `vendor/unrar`, apply the changes above, compare the file list in `build.rs` with `UnRARDll.vcxproj` and the structs in `kibotos-core/src/formats/rar.rs` with `dll.hpp`, update this file, and run `cargo test -p kibotos-core`.
