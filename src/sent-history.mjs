import { confirmAction } from './confirm.mjs';
const byId = (id) => document.getElementById(id);
const dialog = byId('sent-history');
const list = byId('history-list');
const form = byId('history-compose-form');
const body = byId('history-body');
const status = byId('history-status');
let entries = [];
let busy = false;

const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
const current = () => entries.find(entry => String(entry.id) === list.value);
const date = (value) => new Date(value).toLocaleString();
const canFollowUp = (entry) => !!(entry?.thread_id && entry.message_id
  && !['accepted', 'uncertain'].includes(entry.followup_outcome));

function render() {
  const entry = current();
  const eligible = canFollowUp(entry);
  list.disabled = busy || !entries.length;
  byId('history-close').disabled = busy;
  byId('history-message').hidden = !entry;
  byId('history-compose').hidden = !eligible || !form.hidden;
  byId('history-compose').disabled = busy;
  form.querySelector('button').disabled = busy;
  body.readOnly = busy;
  if (!entry) return;
  byId('history-meta').textContent = `From ${entry.sender} to ${entry.recipient} · ${date(entry.accepted_at)}`;
  byId('history-gmail').href = `https://mail.google.com/mail/?authuser=${encodeURIComponent(entry.sender)}#all/${encodeURIComponent(entry.thread_id || entry.gmail_id)}`;
  byId('history-original').textContent = entry.body ?? 'Open Gmail to read this older message.';
  byId('history-previous').hidden = !entry.followup_outcome;
  byId('history-previous-label').textContent = entry.followup_accepted_at
    ? `Follow-up sent ${date(entry.followup_accepted_at)}` : 'Last follow-up attempt';
  byId('history-previous-body').textContent = entry.followup_body ?? '';
  byId('history-availability').textContent = entry.followup_outcome === 'uncertain'
    ? 'Follow-up outcome unknown. Check Gmail Sent before following up again.'
    : !entry.thread_id ? 'Open older messages in Gmail to reply in the same thread.' : '';
}

async function load(keepId) {
  entries = await invoke('gmail_sent_history');
  list.replaceChildren(...entries.map(entry => {
    const option = document.createElement('option');
    option.value = entry.id;
    option.textContent = `${entry.recipient} · ${entry.subject ?? 'Older send'} · ${date(entry.accepted_at)}`;
    return option;
  }));
  if (entries.some(entry => String(entry.id) === keepId)) list.value = keepId;
  form.hidden = !canFollowUp(current()) || !keepId || form.hidden;
  render();
}

byId('history-open').addEventListener('click', async () => {
  if (busy) return;
  dialog.showModal();
  status.textContent = 'Loading sent email…';
  form.hidden = true;
  try {
    await load();
    status.textContent = entries.length ? '' : 'No Gmail sends recorded yet.';
  } catch (error) {
    status.textContent = String(error);
  }
});
byId('history-close').addEventListener('click', () => dialog.close());
dialog.addEventListener('cancel', event => { if (busy) event.preventDefault(); });
list.addEventListener('change', () => {
  form.hidden = true;
  status.textContent = '';
  render();
});
byId('history-compose').addEventListener('click', () => {
  if (!canFollowUp(current())) return;
  body.value = current().followup_body ?? 'Hi,\n\nI wanted to follow up on my note below. I’d still be glad to connect if you have time.\n\nThanks,\nAndrew';
  form.hidden = false;
  render();
  body.focus();
});
form.addEventListener('submit', async event => {
  event.preventDefault();
  const entry = current();
  if (busy || !canFollowUp(entry) || !body.value.trim()) return;
  if (!await confirmAction('Send real follow-up?', `From: ${entry.sender}\nTo: ${entry.recipient}\n\nCheck the Gmail thread for replies before confirming.`, 'Send follow-up')) return;
  busy = true;
  status.textContent = 'Sending follow-up…';
  render();
  try {
    await invoke('gmail_send_followup', { initialId: entry.id, body: body.value });
    form.hidden = true;
    status.textContent = 'Gmail accepted the follow-up. Open or reload Tracker Project to sync it.';
  } catch (error) {
    status.textContent = String(error);
  } finally {
    try {
      await load(String(entry.id));
    } catch {
      entries = [];
      form.hidden = true;
      status.textContent += ' Close and reopen history to check the saved outcome.';
    }
    busy = false;
    render();
  }
});
