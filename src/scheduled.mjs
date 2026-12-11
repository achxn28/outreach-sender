import { formatSendTime } from './send-time.mjs';

const byId = id => document.getElementById(id);
const dialog = byId('scheduled-dialog');
const status = byId('scheduled-status');
const toggle = byId('scheduled-toggle');
const list = byId('scheduled-list');
const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
let busy = false;
let enabled = false;
let previousList = '';

function renderEntries(entries) {
  const snapshot = JSON.stringify(entries);
  if (snapshot === previousList) return;
  previousList = snapshot;
  list.replaceChildren(...entries.map(entry => {
    const row = document.createElement('li');
    const title = document.createElement('strong');
    title.textContent = entry.subject;
    const recipient = document.createElement('div');
    recipient.textContent = `To ${entry.recipient} · From ${entry.sender}`;
    const details = document.createElement('div');
    const held = entries.some(other => other.batch_id === entry.batch_id && other.state !== 'queued');
    details.textContent = entry.state === 'queued'
      ? held ? 'On hold after a problem in this batch.' : formatSendTime(entry.due_at)
      : entry.state === 'needs_check' ? 'Needs check in Gmail Sent' : 'Gmail rejected the send';
    row.append(title, recipient, details);
    if (entry.error) {
      const error = document.createElement('div');
      error.textContent = entry.error;
      row.append(error);
    }
    const queued = entry.state === 'queued';
    const action = document.createElement('button');
    action.type = 'button';
    action.textContent = queued ? 'Cancel scheduled send' : 'Dismiss result';
    action.addEventListener('click', () => void refresh(async () => {
      await invoke(queued ? 'cancel_scheduled' : 'dismiss_schedule_error', { id: entry.id });
      status.textContent = queued ? 'Scheduled send canceled. Draft returned to review.' : 'Result dismissed.';
      window.dispatchEvent(new Event('scheduled-change'));
    }));
    row.append(action);
    return row;
  }));
  if (!entries.length) {
    const message = document.createElement('li');
    message.textContent = 'No scheduled sends.';
    list.append(message);
  }
}

async function refresh(action) {
  if (busy) return;
  busy = true;
  toggle.disabled = true;
  try {
    if (action) {
      status.textContent = '';
      await action();
    }
    const [entries, running] = await Promise.all([invoke('scheduled_entries'), invoke('background_status')]);
    enabled = running;
    toggle.textContent = enabled ? 'Pause background sends' : 'Enable background sends';
    byId('scheduled-background').textContent = enabled
      ? 'Background sends are on while this Mac is awake, signed in, and online.'
      : 'Background sends are paused. Enable them to deliver scheduled mail while Outreach Sender is closed.';
    renderEntries(entries);
  } catch (error) {
    status.textContent = String(error);
  } finally {
    busy = false;
    toggle.disabled = false;
  }
}

byId('scheduled-open').addEventListener('click', () => {
  dialog.showModal();
  void refresh();
});
byId('scheduled-close').addEventListener('click', () => dialog.close());
toggle.addEventListener('click', () => void refresh(async () => {
  enabled = await invoke('set_background_sends', { enabled: !enabled });
}));
window.setInterval(() => {
  if (dialog.open) void refresh();
}, 10_000);
