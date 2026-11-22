# KatzeSystem2 C bindings

The C header is `include/katze_system2.h`. Build the shared library and use
`katze_system2_get_api` to obtain the function table. Development builds use
ABI 0 with the header from the same build.

The sample host runs offscreen with synthetic scripts and audio. From this
crate directory, build and run it on macOS or Linux with the commands below.

```sh
cargo build --locked --release --target-dir target
probe=target/ffi-smoke
python3 examples/fixtures.py "$probe"
case "$(uname -s)" in
  Darwin) library=target/release/libkatze_system2_ffi.dylib; dl_flag= ;;
  Linux) library=target/release/libkatze_system2_ffi.so; dl_flag=-ldl ;;
esac
cc -std=c11 -Wall -Wextra -Werror -pthread -I include \
  examples/smoke.c -o "$probe/host" ${dl_flag:+"$dl_flag"}
"$probe/host" "$PWD/$library" "$probe"
```

On Windows, use MinGW with `-pthread` and pass the path to
`katze_system2_ffi.dll` and the generated fixture directory to the sample host.
