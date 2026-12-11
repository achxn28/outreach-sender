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

Sample batches only support simulation. The sample names and organizations are fictional.

Run the storage tests with `cargo test --locked --manifest-path src-tauri/Cargo.toml`.

## Import drafts from Codex

Click **Prepare next batch** to select up to ten named leads with work email
addresses. This reads the final workbook in Downloads, the sibling
`Tracker-Project` checkout's configured database, and the Sender's active and
archived drafts. It prioritizes shortlist leads and skips known outreach,
scheduled recipients, and uncertain live attempts. If you previously emailed
someone outside Outreach Sender, record that contact in Tracker first.

Add any facts Codex may use about you, click **Generate Codex prompt**, then
paste it into Codex with Outreach Sender open as the project. Codex researches
the selected leads, creates a draft JSON file, and runs the existing import
command. Lead selection and prompt generation need Node 24 and Python 3.
These steps only prepare drafts for review.

Wait for **Saved locally** before switching batches. From the project folder, run:

```sh
npm run outreach -- import --file /path/to/batch.json
npm run outreach -- status
```

Return to the running app after import. It loads the new batch when the
current draft edits are saved and the editor is closed. If the app is closed,
run `npm start`. **Reload saved batch** is also available.

Supply one to ten drafts. Use stable lead IDs from your research source and a
unique batch ID. The first import replaces the sample demo. Each subsequent
import archives the previous imported batch, including its edits and receipt.
Repeating a batch ID leaves saved work unchanged. Use
`npm run outreach -- reopen --batch nyc-professors-1` to restore an archived one.

```json
{
  "schema_version": 1,
  "batch_id": "nyc-professors-1",
  "campaign_id": "nyc-professors",
  "drafts": [
    {
      "lead_id": "example-lead",
      "name": "Example Recipient",
      "organization": "Example Lab",
      "to": "recipient@example.org",
      "subject": "Summer 2027 research inquiry",
      "body": "Hi,\n\nI read about your mapping project and would like to learn more.",
      "contact": "https://example.org/contact",
      "source": "https://example.org/project",
      "research_note": "The mapping project uses low-cost field sensors.",
      "credential_note": "I built the CSV import preview, including validation and an error summary."
    }
  ]
}
```

The two note fields are optional. Include the source-backed detail and the
specific personal contribution used in the draft. The editor displays these
notes separately from the email body.

The importer reports invalid rows and leaves the database unchanged if any row
fails validation. Within a campaign, a lead ID or recipient address can belong
to only one batch. Use `status` to check active and archived lead states before
drafting another batch. `status` prints recipient addresses, so treat its output
as local outreach data.

After a simulation, export its receipt to rehearse the tracker handoff:

```sh
npm run --silent outreach -- receipt --batch nyc-professors-1 > receipt.json
```

The export includes completed and uncertain outcomes from an active or archived
import. It marks the entire receipt as `simulation` and contains no Gmail
message IDs. Simulations created before timestamp support may have a null
`simulated_at` value. The command does not write to the tracker.

## Check the tracker's outreach history

### Import the final outreach workbook

With Node 24 and Python 3 installed, run this from Outreach Sender. The default
Tracker Project checkout is the sibling directory. Use `--tracker /path/to/Tracker-Project`
if it lives elsewhere.

```sh
npm run tracker:import -- --file "$HOME/Downloads/Summer 2027 Outreach - Final.xlsx"
npm run tracker:import -- --file "$HOME/Downloads/Summer 2027 Outreach - Final.xlsx" --apply
```

The first command previews the import and lists workbook leads already marked
contacted in Tracker. The second imports **Professors** and **Startup Outreach**
as Research and Startup opportunities, then syncs confirmed Gmail receipts from
Outreach Sender. It uses Tracker's configured database. Use `--sqlite /path/to/copy.sqlite`
to rehearse against an existing local copy.

New leads start at **Saved**. Existing statuses, notes, and activities are
preserved. The import fills a missing email on a uniquely matched lead and
reports ambiguous matches. Review **Opportunities** in Tracker and filter by
**Contacted** to see leads in that stage. Later stages remain on their current
status, with the outreach recorded in their activity log. Older emails sent
directly in Gmail need to be logged in Tracker separately.

### Watch the final outreach workbook

Run `npm run tracker:watch` from Outreach Sender. It imports
`~/Downloads/Summer 2027 Outreach - Final.xlsx` at startup and checks for saved
changes every 15 seconds while the command is running. It retries if the file
is temporarily missing or Tracker is unavailable. Press Ctrl+C to stop it.

Save changes to that same local file. For a copy kept in another folder, start
the watcher with `npm run tracker:watch -- --file /path/to/workbook.xlsx`.
The watcher reads the local copy. To pick up edits made to a saved ChatGPT file,
download the latest version over that copy.

### Check a draft batch

Before importing, download **Export opportunities** and **Export activities**
from Tracker Project's settings and run:

```sh
npm run --silent outreach -- check --file /path/to/batch.json \
  --opportunities /path/to/opportunities.csv --activities /path/to/activities.csv
```

Review the JSON results by lead ID. `matched` means the address maps to one
active opportunity with no outreach found in the supplied exports.
`contacted` includes the latest recorded initial or follow-up email.
`review_history` means the opportunity is beyond the research stages without
a matching email activity. `ambiguous`, `archived`, and `unmatched` need
manual review before you rely on the match. The check reads the two exports
locally and reflects the history captured when they were downloaded.

## Connect Gmail on macOS

The Gmail account panel can connect and verify one account and send one
explicitly confirmed test email to that same address. The batch review screen
has separate controls for simulated and live sending.

1. In Google Cloud, enable the Gmail API, configure the OAuth consent screen,
   and create an OAuth client of type **Desktop app**. If the app is in Testing,
   add the Google account you plan to use as a test user.
2. Download the client JSON and save it at the location shown under **Gmail
   account**. On macOS the default is
   `~/Library/Application Support/com.andrewchin.outreach-sender/gmail-oauth-client.json`.
   Keep the file outside this repository.
3. Click **Reload setup**, then **Connect Gmail**, and finish consent in your
   browser. The app stores the refresh token in macOS Keychain.
4. Use **Verify connection** to check the saved account or **Send myself a real
   test email** to send a fixed test message to that address. Confirm the address
   before sending. If the result is uncertain, check Gmail Sent before trying
   again.

**Forget on this Mac** removes the local Keychain entry. If a Testing-mode
refresh token expires, use **Reconnect Gmail**.

[Google desktop OAuth setup](https://developers.google.com/identity/protocols/oauth2/native-app)

## Send an approved batch through Gmail

Import a real batch and approve the drafts you want to send. **Simulate**
still runs a rehearsal. To send, choose **Send live via Gmail** and confirm
the displayed Gmail account and recipients. If you already simulated the
batch, choose **Review simulated drafts again** and approve the drafts again.

Sent cards reflect Gmail acceptance. A rejected or uncertain send stops the
batch and leaves later drafts approved. An uncertain recipient is blocked from
resending. Check Gmail Sent before taking further action.

Open or reload Tracker Project's local dashboard to import accepted receipts.
Each recipient needs one open research or startup opportunity with a matching
contact email. The dashboard shows addresses that still need a match. Tracker
uses its saved follow-up interval and imports each Gmail message once.

## Schedule an initial outreach batch

Click **Send live via Gmail** as usual. From 9 a.m. through 4:59 p.m. Eastern
on weekdays, the confirmation offers an immediate send. At other times it
shows the next weekday at 9 a.m. Eastern. Confirm to save the approved
messages in the scheduled queue. The queue persists across app restarts and
switching batches.

Open **Scheduled sends** and choose **Enable background sends** once to let
macOS process the queue with the app closed. Keep this Mac awake, signed in,
and online for delivery at the scheduled time. If it is unavailable, the worker
resumes during the next available send window. macOS may ask you to allow
Keychain access for the worker. The worker is installed in Outreach Sender's
application data folder and can launch independently of the checkout. After
rebuilding the app, pause and re-enable background sends to refresh the worker.

You can cancel an individual queued email and return it to review, or pause
background sends to hold the queue. A Gmail rejection or uncertain delivery
holds later messages in that scheduled batch. Check Gmail Sent for an
uncertain result before taking action. Tracker receipts are created when Gmail
accepts the message. Follow-ups still use the immediate, manually reviewed
send flow in Sent history.

## Sent history and follow-ups

Open **Sent history** to review Gmail-accepted mail. New sends also store the
original message text and threading headers. Choose **Follow up** to edit one
reply, check in Gmail that the recipient has not replied, then confirm **Send
follow-up**. A Gmail-accepted or uncertain follow-up blocks a second attempt.
Older history entries without thread metadata offer **Open in Gmail**.

Reload Tracker Project to log accepted follow-ups and clear the existing
follow-up reminder for the matched opportunity. Check replies in Gmail before
sending. Outreach Sender keeps its send-only Gmail permission.
