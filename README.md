# Outreach Sender

A macOS desktop prototype for reviewing Summer 2027 outreach.

## Run locally

Install Rust and the Xcode Command Line Tools. If you just installed Rust
with rustup, run `source "$HOME/.cargo/env"` before starting.

```sh
npm ci
npm start
```

The app opens with seven sample professor drafts and three sample startup
drafts in a card grid. Turn on **Show full messages** to read the entire batch
in place. Open a card to edit the draft and inspect its sample evidence. With
the grid focused, use the arrow keys to move and A, P, or S to approve, park,
or skip.

Choose **Mixed results** and approve at least three drafts to see Sent, Failed,
and Needs check. Open the failed row to retry it. Choose **All successful** to
exercise the success path. After a send, **Load sample batch** resets the demo.

Run `npm run build` to produce a macOS app bundle under
`src-tauri/target/release/bundle/macos/`.

The Rust app saves the active batch in SQLite at
`~/Library/Application Support/com.andrewchin.outreach-sender/outreach.sqlite3`.
Edits, approvals, parked and skipped drafts, and simulated results survive
quitting the app. Wait for **Saved locally** before closing after a change.
If the app closes during a simulation, pending results become **Needs check**
on the next launch. **Load sample batch** replaces the saved batch and receipt.

Every send is simulated. The sample names and organizations are fictional.

Run the storage tests with `cargo test --locked --manifest-path src-tauri/Cargo.toml`.
