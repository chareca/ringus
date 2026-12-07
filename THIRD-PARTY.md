# Third-party components

`scripts/third-party.py` writes this file. All the licenses permit the distribution with GPL-3.0 and AGPL-3.0.
The app contains the full license texts in `licenses.txt`. The markitdown folder contains the texts of its packages.

The JPEG code is based in part on the work of the Independent JPEG Group.

## Security releases

The scanners do not see MuPDF (a Git commit) and Python (an archive). The maintainer of this repository must follow their security releases:

- MuPDF: <https://mupdf.com/releases> and <https://github.com/messense/mupdf-rs>. Change `rev` in `src-tauri/Cargo.toml`. The `rev` of `mupdf` and of `mupdf-sys` must be the same. `MUPDF_VERSION` in `src-tauri/src/inline.rs` must equal `FZ_VERSION` of that commit (`mupdf-sys/mupdf/include/mupdf/fitz/version.h`): the bindings do not contain `FZ_VERSION`, because `mupdf-sys` removes it in its `build.rs`.
- Python: <https://github.com/astral-sh/python-build-standalone/releases>. Change `scripts/markitdown/build.sh`.

## Rust

| Component | License |
|---|---|
| adler2 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| aes 0.9.4 | MIT OR Apache-2.0 |
| aho-corasick 1.1.5 | Unlicense OR MIT |
| alloc-no-stdlib 2.0.4 | BSD-3-Clause |
| alloc-no-stdlib 3.0.0 | BSD-3-Clause |
| alloc-stdlib 0.2.4 | BSD-3-Clause |
| alloc-stdlib 0.3.0 | BSD-3-Clause |
| anyhow 1.0.105 | MIT OR Apache-2.0 |
| async-broadcast 0.7.2 | MIT OR Apache-2.0 |
| async-channel 2.5.0 | Apache-2.0 OR MIT |
| async-executor 1.14.1 | Apache-2.0 OR MIT |
| async-io 2.6.0 | Apache-2.0 OR MIT |
| async-lock 3.5.0 | Apache-2.0 OR MIT |
| async-process 2.5.0 | Apache-2.0 OR MIT |
| async-recursion 1.2.0 | MIT OR Apache-2.0 |
| async-signal 0.2.14 | Apache-2.0 OR MIT |
| async-task 4.8.0 | Apache-2.0 OR MIT |
| async-trait 0.1.92 | MIT OR Apache-2.0 |
| atk 0.18.2 | MIT |
| atk-sys 0.18.2 | MIT |
| atomic-waker 1.1.2 | Apache-2.0 OR MIT |
| base64 0.21.7 | MIT OR Apache-2.0 |
| base64 0.23.1 | MIT OR Apache-2.0 |
| bit-set 0.8.0 | Apache-2.0 OR MIT |
| bit-vec 0.8.0 | Apache-2.0 OR MIT |
| bitflags 1.3.2 | MIT/Apache-2.0 |
| bitflags 2.13.2 | MIT OR Apache-2.0 |
| block-buffer 0.12.1 | MIT OR Apache-2.0 |
| block-padding 0.4.2 | MIT OR Apache-2.0 |
| block2 0.6.2 | MIT |
| blocking 1.7.0 | Apache-2.0 OR MIT |
| brotli 9.1.5 | BSD-3-Clause AND MIT |
| brotli-decompressor 5.0.3 | BSD-3-Clause/MIT |
| brotli-decompressor 6.4.2 | BSD-3-Clause/MIT |
| bs58 0.5.1 | MIT/Apache-2.0 |
| byteorder 1.5.1 | Unlicense OR MIT |
| bytes 1.12.2 | MIT |
| cairo-rs 0.18.5 | MIT |
| cairo-sys-rs 0.18.2 | MIT |
| camino 1.2.6 | MIT OR Apache-2.0 |
| cargo-platform 0.1.9 | MIT OR Apache-2.0 |
| cargo_metadata 0.19.2 | MIT |
| cbc 0.2.1 | MIT OR Apache-2.0 |
| cfb 0.14.0 | MIT |
| cfg-if 1.0.5 | MIT OR Apache-2.0 |
| chacha20 0.10.2 | MIT OR Apache-2.0 |
| chrono 0.4.45 | MIT OR Apache-2.0 |
| cipher 0.5.2 | MIT OR Apache-2.0 |
| concurrent-queue 2.5.0 | Apache-2.0 OR MIT |
| const-oid 0.10.3 | Apache-2.0 OR MIT |
| cookie 0.18.3 | MIT OR Apache-2.0 |
| core-foundation 0.10.1 | MIT OR Apache-2.0 |
| core-foundation-sys 0.8.7 | MIT OR Apache-2.0 |
| core-graphics 0.25.0 | MIT OR Apache-2.0 |
| core-graphics-types 0.2.0 | MIT OR Apache-2.0 |
| core_detect 1.0.0 | MIT/Apache-2.0 |
| cpubits 0.1.1 | MIT OR Apache-2.0 |
| cpufeatures 0.3.1 | MIT OR Apache-2.0 |
| crc32fast 1.5.6 | MIT OR Apache-2.0 |
| crossbeam-channel 0.5.17 | MIT OR Apache-2.0 |
| crossbeam-utils 0.8.23 | MIT OR Apache-2.0 |
| crypto-common 0.2.2 | MIT OR Apache-2.0 |
| cssparser 0.37.0 | MPL-2.0 |
| cssparser-macros 0.7.1 | MPL-2.0 |
| ctor 1.0.14 | Apache-2.0 OR MIT |
| darling 0.24.1 | MIT |
| darling_core 0.24.1 | MIT |
| darling_macro 0.24.1 | MIT |
| dbus 0.9.12 | Apache-2.0/MIT |
| deranged 0.5.9 | MIT OR Apache-2.0 |
| derive_more 2.1.1 | MIT |
| derive_more-impl 2.1.1 | MIT |
| digest 0.11.3 | MIT OR Apache-2.0 |
| dirs 7.0.0 | MIT OR Apache-2.0 |
| dirs-sys 0.5.0 | MIT OR Apache-2.0 |
| dispatch2 0.3.1 | Zlib OR Apache-2.0 OR MIT |
| displaydoc 0.2.7 | MIT OR Apache-2.0 |
| dlopen2 0.8.2 | MIT |
| dlopen2_derive 0.4.3 | MIT |
| dom_query 0.28.0 | MIT |
| dpi 0.1.2 | Apache-2.0 AND MIT |
| dtoa 1.0.11 | MIT OR Apache-2.0 |
| dtoa-short 0.3.5 | MPL-2.0 |
| dunce 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| dyn-clone 1.0.20 | MIT OR Apache-2.0 |
| ecb 0.2.1 | MIT OR Apache-2.0 |
| embed_plist 1.2.2 | MIT OR Apache-2.0 |
| encoding_rs 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| endi 1.1.1 | MIT |
| enumflags2 0.7.12 | MIT OR Apache-2.0 |
| enumflags2_derive 0.7.12 | MIT OR Apache-2.0 |
| equivalent 1.0.3 | Apache-2.0 OR MIT |
| erased-serde 0.4.11 | MIT OR Apache-2.0 |
| errno 0.3.15 | MIT OR Apache-2.0 |
| event-listener 5.4.2 | Apache-2.0 OR MIT |
| event-listener-strategy 0.5.4 | Apache-2.0 OR MIT |
| fastrand 2.5.0 | Apache-2.0 OR MIT |
| fdeflate 0.3.7 | MIT OR Apache-2.0 |
| field-offset 0.3.6 | MIT OR Apache-2.0 |
| flate2 1.1.11 | MIT OR Apache-2.0 |
| fnv 1.0.7 | Apache-2.0 / MIT |
| foldhash 0.2.0 | Zlib |
| foreign-types 0.5.0 | MIT/Apache-2.0 |
| foreign-types-macros 0.2.4 | MIT/Apache-2.0 |
| foreign-types-shared 0.3.1 | MIT/Apache-2.0 |
| form_urlencoded 1.2.3 | MIT OR Apache-2.0 |
| futures-channel 0.3.34 | MIT OR Apache-2.0 |
| futures-core 0.3.34 | MIT OR Apache-2.0 |
| futures-executor 0.3.34 | MIT OR Apache-2.0 |
| futures-io 0.3.34 | MIT OR Apache-2.0 |
| futures-lite 2.7.0 | Apache-2.0 OR MIT |
| futures-macro 0.3.34 | MIT OR Apache-2.0 |
| futures-sink 0.3.34 | MIT OR Apache-2.0 |
| futures-task 0.3.34 | MIT OR Apache-2.0 |
| futures-util 0.3.34 | MIT OR Apache-2.0 |
| gdk 0.18.2 | MIT |
| gdk-pixbuf 0.18.5 | MIT |
| gdk-pixbuf-sys 0.18.0 | MIT |
| gdk-sys 0.18.2 | MIT |
| gdkwayland-sys 0.18.2 | MIT |
| gdkx11 0.18.2 | MIT |
| gdkx11-sys 0.18.2 | MIT |
| getrandom 0.3.4 | MIT OR Apache-2.0 |
| getrandom 0.4.3 | MIT OR Apache-2.0 |
| gio 0.18.4 | MIT |
| gio-sys 0.18.1 | MIT |
| glib 0.18.5 | MIT |
| glib-macros 0.18.5 | MIT |
| glib-sys 0.18.1 | MIT |
| glob 0.3.4 | MIT OR Apache-2.0 |
| gobject-sys 0.18.0 | MIT |
| gtk 0.18.2 | MIT |
| gtk-sys 0.18.2 | MIT |
| gtk3-macros 0.18.2 | MIT |
| hashbrown 0.12.3 | MIT OR Apache-2.0 |
| hashbrown 0.17.2 | MIT OR Apache-2.0 |
| heck 0.4.1 | MIT OR Apache-2.0 |
| heck 0.5.0 | MIT OR Apache-2.0 |
| hex 0.4.3 | MIT OR Apache-2.0 |
| html5ever 0.39.0 | MIT OR Apache-2.0 |
| http 1.6.0 | MIT OR Apache-2.0 |
| hybrid-array 0.4.15 | MIT OR Apache-2.0 |
| iana-time-zone 0.1.65 | MIT OR Apache-2.0 |
| ico 0.6.0 | MIT |
| icu_collections 2.4.0 | Unicode-3.0 |
| icu_locale_core 2.4.0 | Unicode-3.0 |
| icu_normalizer 2.4.0 | Unicode-3.0 |
| icu_normalizer_data 2.4.0 | Unicode-3.0 |
| icu_properties 2.4.0 | Unicode-3.0 |
| icu_properties_data 2.4.0 | Unicode-3.0 |
| icu_provider 2.4.0 | Unicode-3.0 |
| ident_case 1.0.1 | MIT/Apache-2.0 |
| idna 1.1.0 | MIT OR Apache-2.0 |
| idna_adapter 1.2.2 | Apache-2.0 OR MIT |
| indexmap 1.9.3 | Apache-2.0 OR MIT |
| indexmap 2.14.2 | Apache-2.0 OR MIT |
| infer 0.22.0 | MIT |
| inout 0.2.6 | MIT OR Apache-2.0 |
| is-docker 0.2.0 | MIT |
| is-wsl 0.4.0 | MIT |
| itoa 1.0.19 | MIT OR Apache-2.0 |
| javascriptcore-rs 1.1.2 | MIT |
| javascriptcore-rs-sys 1.1.1 | MIT |
| jiff 0.2.46 | Unlicense OR MIT |
| jiff 1.1.0 | Unlicense OR MIT |
| jiff-core 0.1.8 | Unlicense OR MIT |
| jiff-core 1.1.0 | Unlicense OR MIT |
| jiff-tzdb 0.1.10 | Unlicense OR MIT |
| jiff-tzdb 1.0.0 | Unlicense OR MIT |
| jiff-tzdb-platform 0.1.3 | Unlicense OR MIT |
| jiff-tzdb-platform 1.0.0 | Unlicense OR MIT |
| json-patch 4.2.0 | MIT/Apache-2.0 |
| jsonptr 0.7.1 | MIT OR Apache-2.0 |
| keyboard-types 0.8.3 | MIT OR Apache-2.0 |
| libappindicator 0.9.0 | Apache-2.0 OR MIT |
| libappindicator-sys 0.9.0 | Apache-2.0 OR MIT |
| libc 0.2.191 | MIT OR Apache-2.0 |
| libdbus-sys 0.2.7 | Apache-2.0/MIT |
| libloading 0.7.4 | ISC |
| linux-raw-sys 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| litemap 0.8.3 | Unicode-3.0 |
| lock_api 0.4.14 | MIT OR Apache-2.0 |
| log 0.4.35 | MIT OR Apache-2.0 |
| lopdf 0.47.0 | MIT |
| markup5ever 0.39.0 | MIT OR Apache-2.0 |
| md-5 0.11.0 | MIT OR Apache-2.0 |
| memchr 2.8.3 | Unlicense OR MIT |
| memoffset 0.9.1 | MIT |
| mime 0.3.18 | MIT OR Apache-2.0 |
| miniz_oxide 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| miniz_oxide 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| mio 1.2.5 | MIT |
| muda 0.20.0 | Apache-2.0 OR MIT |
| multiversion_no_op 1.0.0 | Apache-2.0 OR MIT |
| mupdf 0.8.0 | AGPL-3.0 |
| mupdf-sys 0.8.0 | AGPL-3.0 |
| new_debug_unreachable 1.0.6 | MIT |
| nom 8.0.0 | MIT |
| num-conv 0.2.2 | MIT OR Apache-2.0 |
| num-traits 0.2.19 | MIT OR Apache-2.0 |
| objc2 0.6.5 | MIT |
| objc2-app-kit 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-foundation 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-graphics 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-encode 4.1.0 | MIT |
| objc2-exception-helper 0.1.1 | Zlib OR Apache-2.0 OR MIT |
| objc2-foundation 0.3.2 | MIT |
| objc2-io-surface 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-quartz-core 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-web-kit 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| once_cell 1.21.4 | MIT OR Apache-2.0 |
| open 5.4.5 | MIT |
| option-ext 0.2.0 | MPL-2.0 |
| ordered-stream 0.2.0 | MIT OR Apache-2.0 |
| pango 0.18.3 | MIT |
| pango-sys 0.18.0 | MIT |
| parking 2.2.1 | Apache-2.0 OR MIT |
| parking_lot 0.12.5 | MIT OR Apache-2.0 |
| parking_lot_core 0.9.12 | MIT OR Apache-2.0 |
| percent-encoding 2.3.2 | MIT OR Apache-2.0 |
| phf 0.13.1 | MIT |
| phf_generator 0.13.1 | MIT |
| phf_macros 0.13.1 | MIT |
| phf_shared 0.13.1 | MIT |
| pin-project-lite 0.2.19 | Apache-2.0 OR MIT |
| piper 0.2.5 | MIT OR Apache-2.0 |
| plist 1.10.5 | MIT |
| png 0.18.1 | MIT OR Apache-2.0 |
| polling 3.12.0 | Apache-2.0 OR MIT |
| potential_utf 0.1.6 | Unicode-3.0 |
| powerfmt 0.2.1 | MIT OR Apache-2.0 |
| precomputed-hash 0.1.1 | MIT |
| proc-macro-crate 1.3.1 | MIT OR Apache-2.0 |
| proc-macro-crate 2.0.2 | MIT OR Apache-2.0 |
| proc-macro-crate 3.5.0 | MIT OR Apache-2.0 |
| proc-macro-error 1.0.4 | MIT OR Apache-2.0 |
| proc-macro-error-attr 1.0.4 | MIT OR Apache-2.0 |
| proc-macro2 1.0.107 | MIT OR Apache-2.0 |
| quick-xml 0.42.0 | MIT |
| quote 1.0.47 | MIT OR Apache-2.0 |
| rand 0.10.4 | MIT OR Apache-2.0 |
| rand_core 0.10.1 | MIT OR Apache-2.0 |
| rangemap 1.9.0 | MIT/Apache-2.0 |
| raw-window-handle 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| ref-cast 1.0.27 | MIT OR Apache-2.0 |
| ref-cast-impl 1.0.27 | MIT OR Apache-2.0 |
| regex 1.13.2 | MIT OR Apache-2.0 |
| regex-automata 0.4.19 | MIT OR Apache-2.0 |
| regex-syntax 0.8.12 | MIT OR Apache-2.0 |
| rfd 0.17.2 | MIT |
| rustc-hash 2.1.3 | Apache-2.0 OR MIT |
| rustix 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| same-file 1.0.6 | Unlicense/MIT |
| schemars 0.8.22 | MIT |
| schemars 0.9.0 | MIT |
| schemars 1.2.3 | MIT |
| schemars_derive 0.8.22 | MIT |
| scopeguard 1.2.0 | MIT OR Apache-2.0 |
| selectors 0.38.0 | MPL-2.0 |
| semver 1.0.28 | MIT OR Apache-2.0 |
| serde 1.0.229 | MIT OR Apache-2.0 |
| serde-untagged 0.1.9 | MIT OR Apache-2.0 |
| serde_core 1.0.229 | MIT OR Apache-2.0 |
| serde_derive 1.0.229 | MIT OR Apache-2.0 |
| serde_derive_internals 0.29.1 | MIT OR Apache-2.0 |
| serde_json 1.0.154 | MIT OR Apache-2.0 |
| serde_repr 0.1.21 | MIT OR Apache-2.0 |
| serde_spanned 0.6.9 | MIT OR Apache-2.0 |
| serde_spanned 1.1.3 | MIT OR Apache-2.0 |
| serde_with 3.25.0 | MIT OR Apache-2.0 |
| serde_with_macros 3.25.0 | MIT OR Apache-2.0 |
| serialize-to-javascript 0.1.2 | MIT OR Apache-2.0 |
| serialize-to-javascript-impl 0.1.2 | MIT OR Apache-2.0 |
| servo_arc 0.4.3 | MIT OR Apache-2.0 |
| sha2 0.11.3 | MIT OR Apache-2.0 |
| signal-hook-registry 1.4.8 | MIT OR Apache-2.0 |
| simd-adler32 0.3.10 | MIT |
| simdutf8 0.1.5 | MIT OR Apache-2.0 |
| siphasher 1.0.4 | MIT OR Apache-2.0 |
| slab 0.4.12 | MIT |
| smallvec 1.16.6 | MIT OR Apache-2.0 |
| socket2 0.6.5 | MIT OR Apache-2.0 |
| softbuffer 0.4.8 | MIT OR Apache-2.0 |
| soup3 0.5.0 | MIT |
| soup3-sys 0.5.0 | MIT |
| stable_deref_trait 1.2.1 | MIT OR Apache-2.0 |
| string_cache 0.9.0 | MIT OR Apache-2.0 |
| stringprep 0.1.5 | MIT/Apache-2.0 |
| strsim 0.11.1 | MIT |
| swift-rs 1.0.9 | MIT OR Apache-2.0 |
| syn 1.0.109 | MIT OR Apache-2.0 |
| syn 2.0.119 | MIT OR Apache-2.0 |
| syn 3.0.10 | MIT OR Apache-2.0 |
| synstructure 0.14.0 | MIT |
| sys-locale 0.3.2 | MIT OR Apache-2.0 |
| tao 0.37.3 | Apache-2.0 |
| tauri 2.12.7 | Apache-2.0 OR MIT |
| tauri-codegen 2.7.6 | Apache-2.0 OR MIT |
| tauri-macros 2.7.6 | Apache-2.0 OR MIT |
| tauri-plugin-dialog 2.8.4 | Apache-2.0 OR MIT |
| tauri-plugin-fs 2.7.1 | Apache-2.0 OR MIT |
| tauri-plugin-opener 2.7.3 | Apache-2.0 OR MIT |
| tauri-plugin-single-instance 2.5.5 | Apache-2.0 OR MIT |
| tauri-runtime 2.12.4 | Apache-2.0 OR MIT |
| tauri-runtime-wry 2.12.5 | Apache-2.0 OR MIT |
| tauri-utils 2.10.4 | Apache-2.0 OR MIT |
| tendril 0.5.1 | MIT OR Apache-2.0 |
| thiserror 1.0.69 | MIT OR Apache-2.0 |
| thiserror 2.0.21 | MIT OR Apache-2.0 |
| thiserror-impl 1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl 2.0.21 | MIT OR Apache-2.0 |
| time 0.3.55 | MIT OR Apache-2.0 |
| time-core 0.1.9 | MIT OR Apache-2.0 |
| time-macros 0.2.32 | MIT OR Apache-2.0 |
| tinystr 0.8.5 | Unicode-3.0 |
| tinyvec 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| tokio 1.54.1 | MIT |
| toml 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime 0.6.3 | MIT OR Apache-2.0 |
| toml_datetime 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_edit 0.19.15 | MIT OR Apache-2.0 |
| toml_edit 0.20.2 | MIT OR Apache-2.0 |
| toml_edit 0.25.21+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_parser 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_writer 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 |
| tracing 0.1.44 | MIT |
| tracing-attributes 0.1.31 | MIT |
| tracing-core 0.1.36 | MIT |
| tray-icon 0.25.1 | MIT OR Apache-2.0 |
| typeid 1.0.3 | MIT OR Apache-2.0 |
| typenum 1.20.1 | MIT OR Apache-2.0 |
| unicode-bidi 0.3.18 | MIT OR Apache-2.0 |
| unicode-ident 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-normalization 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-properties 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-segmentation 1.13.3 | MIT OR Apache-2.0 |
| url 2.5.9 | MIT OR Apache-2.0 |
| urlpattern 0.6.0 | MIT |
| utf8_iter 1.1.0 | Apache-2.0 OR MIT |
| utf_types 1.0.0 | Apache-2.0 OR MIT |
| uuid 1.29.3 | Apache-2.0 OR MIT |
| walkdir 2.5.1 | Unlicense/MIT |
| web-time 1.1.0 | MIT OR Apache-2.0 |
| web_atoms 0.2.6 | MIT OR Apache-2.0 |
| webkit2gtk 2.0.2 | MIT |
| webkit2gtk-sys 2.0.2 | MIT |
| webview2-com 0.39.1 | MIT |
| webview2-com-macros 0.8.1 | MIT |
| webview2-com-sys 0.39.1 | MIT |
| weezl 0.2.1 | MIT OR Apache-2.0 |
| winapi-util 0.1.11 | Unlicense OR MIT |
| window-vibrancy 0.8.1 | Apache-2.0 OR MIT |
| windows 0.62.2 | MIT OR Apache-2.0 |
| windows-collections 0.3.2 | MIT OR Apache-2.0 |
| windows-core 0.62.2 | MIT OR Apache-2.0 |
| windows-future 0.3.2 | MIT OR Apache-2.0 |
| windows-implement 0.60.2 | MIT OR Apache-2.0 |
| windows-interface 0.59.3 | MIT OR Apache-2.0 |
| windows-link 0.101.0 | MIT OR Apache-2.0 |
| windows-link 0.2.1 | MIT OR Apache-2.0 |
| windows-numerics 0.3.1 | MIT OR Apache-2.0 |
| windows-result 0.4.1 | MIT OR Apache-2.0 |
| windows-strings 0.5.1 | MIT OR Apache-2.0 |
| windows-sys 0.101.0 | MIT OR Apache-2.0 |
| windows-sys 0.61.2 | MIT OR Apache-2.0 |
| windows-threading 0.2.1 | MIT OR Apache-2.0 |
| windows-version 0.1.7 | MIT OR Apache-2.0 |
| winnow 0.5.40 | MIT |
| winnow 1.0.5 | MIT |
| writeable 0.6.4 | Unicode-3.0 |
| wry 0.57.4 | Apache-2.0 OR MIT |
| x11 2.21.0 | MIT |
| x11-dl 2.21.0 | MIT |
| yoke 0.8.4 | Unicode-3.0 |
| yoke-derive 0.8.4 | Unicode-3.0 |
| zbus 5.19.0 | MIT |
| zbus_macros 5.19.0 | MIT |
| zbus_names 4.3.5 | MIT |
| zcheapstr 1.4.0 | MIT |
| zerocopy 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerocopy-derive 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerofrom 0.1.8 | Unicode-3.0 |
| zerofrom-derive 0.1.8 | Unicode-3.0 |
| zerotrie 0.2.5 | Unicode-3.0 |
| zerovec 0.11.9 | Unicode-3.0 |
| zerovec-derive 0.11.7 | Unicode-3.0 |
| zlib-rs 0.6.9 | Zlib |
| zmij 1.0.23 | MIT |
| zvariant 5.15.1 | MIT |
| zvariant_derive 5.15.1 | MIT |
| zvariant_utils 4.2.0 | MIT |

## MuPDF (C and C++)

| Component | License |
|---|---|
| extract | AGPL-3.0 |
| FreeType | FTL |
| gumbo-parser | Apache-2.0 |
| HarfBuzz | MIT-Modern-Variant |
| jbig2dec | AGPL-3.0 |
| libjpeg | IJG |
| Little CMS | MIT |
| MuPDF | AGPL-3.0 |
| OpenJPEG | BSD-2-Clause |
| URW fonts | OFL-1.1 |
| zlib | Zlib |

## JavaScript

| Component | License |
|---|---|
| @tauri-apps/api 2.12.5 | Apache-2.0 OR MIT |
| @tauri-apps/plugin-dialog 2.8.4 | MIT OR Apache-2.0 |
| @tauri-apps/plugin-opener 2.7.3 | MIT OR Apache-2.0 |

## Fonts

| Component | License |
|---|---|
| Pixelify Sans | OFL-1.1 |
| Silkscreen | OFL-1.1 |

## Python and markitdown

| Component | License |
|---|---|
| beautifulsoup4 4.15.0 | MIT License |
| certifi 2026.11.20 | Mozilla Public License 2.0 (MPL 2.0) |
| cffi 2.1.1 | MIT-0 |
| charset-normalizer 3.5.3 | MIT |
| cobble 0.1.4 | BSD License |
| cryptography 50.0.2 | Apache-2.0 OR BSD-3-Clause |
| defusedxml 0.7.1 | Python Software Foundation License |
| et_xmlfile 2.0.0 | MIT License |
| idna 3.20 | BSD-3-Clause |
| lxml 6.1.3 | BSD-3-Clause |
| mammoth 1.13.0 | BSD License |
| markdownify 1.2.4 | MIT License |
| markitdown 0.1.9 | MIT |
| numpy 2.5.5 | BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0 |
| olefile 0.47 | BSD License |
| openpyxl 3.1.5 | MIT License |
| pandas 3.1.1 | BSD-3-Clause |
| pdfminer.six 20260107 | MIT |
| pdfplumber 0.11.11 | MIT License |
| pillow 13.0.0 | MIT-CMU |
| pycparser 3.12 | BSD-3-Clause |
| pypdfium2 5.15.2 | BSD-3-Clause, Apache-2.0, dependency licenses |
| Python 3.13 | PSF-2.0 |
| python-dateutil 4.0.0 | BSD-3-Clause |
| python-pptx 1.0.2 | MIT License |
| requests 2.34.2 | Apache Software License |
| soupsieve 4.1.3 | MIT |
| typing_extensions 4.16.0 | PSF-2.0 |
| tzdata 2026.6 | Apache-2.0 |
| urllib3 2.8.0 | MIT |
| xlrd 2.0.2 | BSD License |
| xlsxwriter 3.3.4 | BSD-2-Clause |
