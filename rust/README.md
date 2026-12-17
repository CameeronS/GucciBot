# T3Bot's logic in Rust

The start of T3Bot for Mac and Windows. `core` holds everything that has no sound or window: talking to
T3 Code, the bots and their messages, the sign-in. The Swift app in `Sources` is still the one to use.

```sh
cargo test                                             # in this folder
./parity/record.sh && cargo test --test parity         # after the Swift logic changed
cargo run --example live -- /tmp/some-folder           # a short talk with the real T3 Code
```

`parity/record.sh` runs the Swift code over written and made-up cases and saves its answers in
`parity/golden.json`. Whatever then fails in Rust is what still has to be carried over.
