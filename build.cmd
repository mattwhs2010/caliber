@echo off
rem Build the editor. Requires the MinGW-w64 toolchain at C:\Users\Public\mingw64.
setlocal
set "PATH=C:\Users\Public\mingw64\bin;%PATH%"
cargo build --release %*
