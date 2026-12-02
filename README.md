# Outreach Sender

A macOS desktop prototype for reviewing Summer 2027 outreach.

## Run locally

```sh
npm ci
npm start
```

The app opens with seven sample professor drafts and three sample startup
drafts. Select a row to edit it and inspect its sample evidence. With the queue
focused, use the arrow keys to move and A, P, or S to approve, park, or skip.

Choose **Mixed results** and approve at least three drafts to see Sent, Failed,
and Needs check. Open the failed row to retry it. Choose **All successful** to
exercise the success path. After a send, **Load sample batch** resets the demo.

The prototype uses Electron, keeps draft state in memory, and simulates every
send. The sample names and organizations are fictional.
