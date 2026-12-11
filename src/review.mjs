import { confirmAction } from './confirm.mjs';
import { formatSendTime } from './send-time.mjs';
import { createBatchStorage } from './batch-storage.mjs';
import { makeDrafts, getOpener, canApprove, editDraft, demoOutcome } from './drafts.mjs';

const byId = (id) => document.getElementById(id);
const fields = ['to', 'subject', 'body'];
const terminal = ['Sending', 'Sent', 'Failed', 'Needs check'];
const readOnly = state => state === 'Scheduled' || terminal.includes(state);
const isSimulatedOutcome = (draft) => !draft.live_result && terminal.includes(draft.state);
const trimmed = (state) => state.toLowerCase().replace(' ', '-');
const storage = createBatchStorage((command, args) => window.__TAURI__.core.invoke(command, args));
let drafts = [];
let selected;
let batchIdentity = {};
let ready = false;
let saveError = '';
let writes = 0;
let busy = false;
let liveBusy = false;
let receipt = false;
let completed = 0;
let submitted = 0;
let checkingBatch = false;
let batchAvailable = false;

async function checkForImportedBatch() {
  if (!ready || checkingBatch || document.hidden) return;
  checkingBatch = true;
  try {
    const saved = await storage.latest();
    batchAvailable = !!saved?.batch.batch_id && saved.batch.batch_id !== batchIdentity.batch_id;
    if (saved && saved.revision > storage.revision() && !busy && !writes && !saveError
        && document.hasFocus() && !document.querySelector('dialog[open]')) {
      if (batchAvailable) {
        byId('parked').checked = false;
        byId('queue-feedback').textContent = '';
      }
      await restoreBatch(saved);
      batchAvailable = false;
    }
  } catch {
    // A failed background check leaves the current batch and its edits in place.
  } finally {
    checkingBatch = false;
    renderStatus();
  }
}

async function persist() {
  writes += 1;
  renderStatus();
  try {
    await storage.save({ ...batchIdentity, drafts, receipt });
    saveError = '';
    return true;
  } catch (error) {
    saveError = String(error);
    return false;
  } finally {
    writes -= 1;
    renderStatus();
    if (!writes && batchAvailable) void checkForImportedBatch();
  }
}

function visibleDrafts() {
  return drafts.filter((draft) => draft.state !== 'Parked' || byId('parked').checked);
}

function renderQueue() {
  const rows = byId('rows');
  const focused = document.activeElement?.dataset.id;
  const visible = visibleDrafts();
  const existing = new Map([...rows.querySelectorAll('.row')].map((row) => [row.dataset.id, row]));
  const next = visible.map((draft) => {
    const row = existing.get(String(draft.id)) ?? byId('row-template').content.firstElementChild.cloneNode(true);
    row.dataset.id = draft.id;
    row.dataset.state = trimmed(draft.state);
    row.setAttribute('aria-pressed', String(draft === selected));
    row.tabIndex = draft === selected || (!visible.includes(selected) && draft === visible[0]) ? 0 : -1;
    row.querySelector('.identity strong').textContent = draft.name;
    row.querySelector('.identity small').textContent = draft.organization;
    row.querySelector('.preview strong').textContent = draft.subject;
    row.querySelector('.opener').textContent = getOpener(draft.body);
    row.querySelector('.full-body').textContent = draft.body;
    row.querySelector('.state').textContent = draft.state === 'Sent'
      ? draft.live_result ? 'Sent via Gmail' : 'Simulated'
      : draft.state;
    row.onclick = () => selectDraft(draft);
    return row;
  });
  if (next.length !== rows.children.length || next.some((row, index) => row !== rows.children[index])) {
    rows.replaceChildren(...next);
  }
  if (focused) (rows.querySelector(`[data-id="${focused}"]`) || rows.querySelector('[tabindex="0"]'))?.focus();
  if (ready && !visible.length) rows.textContent = 'No visible drafts. Show parked to review them.';
}

function renderStatus() {
  const approved = drafts.filter((draft) => draft.state === 'Approved').length;
  const count = (state) => drafts.filter((draft) => draft.state === state).length;
  byId('heading').textContent = receipt ? 'Batch receipt' : 'Review batch';
  byId('batch-label').textContent = batchIdentity.batch_id
    ? `${batchIdentity.campaign_id} / ${batchIdentity.batch_id}`
    : 'Summer 2027 / Professors + startups';
  byId('evidence-type').hidden = !!batchIdentity.batch_id;
  byId('progress').textContent = `${drafts.length} drafts · ${count('Parked')} parked`;
  byId('total').textContent = busy
    ? liveBusy ? 'Sending live via Gmail…' : `${completed} of ${submitted} results received`
    : count('Scheduled') ? `${count('Scheduled')} scheduled · ${approved} approved`
    : receipt
    ? `${count('Sent')} sent · ${count('Failed')} failed · ${count('Needs check')} need checking`
    : `${approved} approved of ${drafts.length} drafts`;
  byId('send').textContent = liveBusy ? 'Simulate' : busy ? `Sending ${completed} of ${submitted}` : `Simulate ${approved} approved`;
  byId('send').disabled = !ready || busy || !!saveError || !approved;
  byId('scenario').disabled = busy;
  byId('send-live').hidden = !batchIdentity.batch_id;
  byId('send-live').disabled = !ready || busy || !!writes || !!saveError || !approved;
  byId('reset').hidden = !receipt || busy || !!batchIdentity.batch_id;
  byId('reset').disabled = !!saveError;
  byId('reset-simulation').hidden = busy || !batchIdentity.batch_id || !drafts.some(isSimulatedOutcome);
  byId('reset-simulation').disabled = !!saveError || !!writes;
  byId('reload-batch').disabled = busy || writes > 0;
  const storageStatus = writes ? 'Saving locally…' : saveError
    ? `Storage error: ${saveError}` : ready ? 'Saved locally' : 'Loading drafts…';
  const notice = batchAvailable ? ' A newly imported batch is available.' : '';
  byId('storage-status').textContent = storageStatus + notice;
  byId('editor-storage-status').textContent = storageStatus + notice;
  for (const id of ['retry-save', 'retry-editor-save']) {
    byId(id).hidden = !ready || !saveError || !!writes;
  }
}

function renderEditor(fill) {
  if (!selected) return;
  const { name, organization, campaign, state } = selected;
  byId('recipient').textContent = name;
  byId('organization').textContent = organization;
  byId('campaign').textContent = campaign;
  const locked = busy || readOnly(state);
  for (const field of fields) {
    if (fill) byId(field).value = selected[field];
    byId(field).readOnly = locked;
  }
  byId('research-note').textContent = selected.research_note?.trim() || 'No research note supplied.';
  byId('credential-note').textContent = selected.credential_note?.trim() || 'No credential note supplied.';
  for (const field of ['contact', 'source']) byId(field).href = selected[field];
  byId('feedback').textContent = {
    Sending: 'Waiting for the simulated response.',
    Sent: 'Accepted in the simulation.',
    Failed: 'Simulated rejection. Retry this message on its own.',
    'Needs check': 'The simulation was interrupted or timed out. No email was sent.'
  }[state] ?? '';
  if (selected.live_result) byId('feedback').textContent = selected.live_result;
  byId('approve').disabled = locked || state === 'Approved';
  byId('approve').innerHTML = state === 'Approved' ? 'Approved' : 'Approve <kbd>A</kbd>';
  byId('park').hidden = locked;
  byId('skip').hidden = locked;
  byId('approve').hidden = locked && (state !== 'Failed' || !!selected.live_result);
  if (state === 'Failed') {
    byId('approve').textContent = 'Retry simulation';
    byId('approve').disabled = busy || !!saveError;
  }
}

function render(fill = true) {
  renderQueue();
  renderStatus();
  renderEditor(fill);
}

function selectDraft(draft) {
  selected = draft;
  byId('queue-feedback').textContent = '';
  render();
  byId('editor').showModal();
}

function mark(state) {
  if (busy || !selected || readOnly(selected.state)) return;
  if (state === 'Approved' && !canApprove(selected)) {
    const feedback = byId('editor').open ? 'feedback' : 'queue-feedback';
    byId(feedback).textContent = 'Check the address, subject, message, and sources before approving.';
    return;
  }
  byId('queue-feedback').textContent = '';
  selected.state = state;
  void persist();
  if (state === 'Parked' && !byId('parked').checked) {
    selected = visibleDrafts()[0];
    byId('editor').close();
  }
  render();
}

async function sendBatch(batch) {
  if (!ready || busy || saveError || !batch.length) return;
  busy = true;
  submitted = batch.length;
  completed = 0;
  const scenario = byId('scenario').value;
  const previousStates = batch.map((draft) => ({ state: draft.state, live_result: draft.live_result }));
  for (const draft of batch) {
    draft.attempts += 1;
    draft.state = 'Sending';
    draft.live_result = undefined;
  }
  render();
  if (!await persist()) {
    batch.forEach((draft, index) => {
      Object.assign(draft, previousStates[index]);
      draft.attempts -= 1;
    });
    busy = false;
    const validationError = saveError.startsWith('Duplicate recipient') ? saveError : '';
    if (validationError) saveError = '';
    render();
    if (validationError) {
      const feedback = byId('editor').open ? 'feedback' : 'queue-feedback';
      byId(feedback).textContent = validationError;
    }
    return;
  }
  byId('queue-feedback').textContent = '';
  byId('send').classList.remove('burst');
  requestAnimationFrame(() => byId('send').classList.add('burst'));
  setTimeout(() => {
    receipt = true;
    renderStatus();
  }, matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 500);
  await Promise.all(batch.map(async (draft, index) => {
    await new Promise((resolve) => setTimeout(resolve, 720 + index * 210));
    draft.state = demoOutcome(scenario, index, draft.attempts);
    draft.simulated_at = new Date().toISOString();
    completed += 1;
    render();
    await persist();
  }));
  busy = false;
  render();
  if (batchAvailable) void checkForImportedBatch();
}

for (const field of fields) {
  byId(field).addEventListener('input', (event) => {
    editDraft(selected, field, event.target.value);
    void persist();
    render(false);
  });
}
byId('approve').addEventListener('click', () => {
  if (selected?.state === 'Failed') void sendBatch([selected]);
  else mark('Approved');
});
byId('park').addEventListener('click', () => mark('Parked'));
byId('skip').addEventListener('click', () => mark('Skipped'));
byId('parked').addEventListener('change', () => {
  if (!visibleDrafts().includes(selected)) selected = visibleDrafts()[0];
  render();
});
byId('close').addEventListener('click', () => byId('editor').close());
byId('editor').addEventListener('close', () => {
  const target = byId('rows').querySelector('[tabindex="0"]') ?? byId('parked');
  target.focus();
});
byId('rows').addEventListener('keydown', (event) => {
  const visible = visibleDrafts();
  const columns = getComputedStyle(byId('rows')).gridTemplateColumns.split(' ').length;
  const direction = { ArrowUp: -columns, ArrowDown: columns, ArrowLeft: -1, ArrowRight: 1 }[event.key];
  if (direction && visible.length) {
    event.preventDefault();
    const current = visible.findIndex((draft) => String(draft.id) === event.target.dataset.id);
    selected = visible[Math.max(0, Math.min(current + direction, visible.length - 1))];
    render();
    byId('rows').querySelector('[aria-pressed="true"]')?.focus();
  } else if (!event.metaKey && !event.ctrlKey && !event.altKey) {
    const state = { a: 'Approved', p: 'Parked', s: 'Skipped' }[event.key.toLowerCase()];
    if (state) {
      event.preventDefault();
      mark(state);
    }
  }
});
byId('send-live').addEventListener('click', async () => {
  const approved = drafts.filter(draft => draft.state === 'Approved');
  if (!ready || busy || writes || saveError || !batchIdentity.batch_id || !approved.length) return;
  if (!approved.every(canApprove)) {
    byId('queue-feedback').textContent = 'Review any incomplete approved drafts before sending live.';
    return;
  }
  const revision = storage.revision();
  busy = true;
  render();
  let attempted = false;
  try {
    const invoke = window.__TAURI__.core.invoke;
    const [{ email }, dueAt] = await Promise.all([invoke('gmail_status'), invoke('next_send_time')]);
    if (!email) throw new Error('Connect Gmail before sending live.');
    const scheduled = dueAt !== null;
    const running = scheduled && await invoke('background_status');
    const recipients = approved.map(draft => draft.to.trim()).join('\n');
    const scheduleDetails = scheduled ? `\n\nSend time: ${formatSendTime(dueAt)}.${
      running ? '' : '\nEnable background sends in Scheduled sends to deliver this queue.'
    }` : '';
    const label = scheduled ? 'Schedule' : 'Send';
    const title = scheduled ? 'Schedule Gmail send?' : 'Send live via Gmail?';
    if (!await confirmAction(title, `From: ${email}\n\nTo:\n${recipients}${scheduleDetails}`, `${label} ${approved.length} ${approved.length === 1 ? 'email' : 'emails'}`)) return;
    liveBusy = true;
    render();
    attempted = true;
    if (scheduled) {
      const count = await invoke('schedule_approved', { expectedEmail: email, revision, dueAt });
      byId('queue-feedback').textContent = `Scheduled ${count} for ${formatSendTime(dueAt)}.${
        running ? '' : ' Enable background sends in Scheduled sends.'
      }`;
    } else {
      const result = await invoke('gmail_send_approved', { expectedEmail: email, revision });
      byId('queue-feedback').textContent = `Gmail accepted ${result.accepted}. Rejected: ${result.rejected}. Needs check: ${result.uncertain}.`;
    }
  } catch (error) {
    byId('queue-feedback').textContent = String(error);
  } finally {
    if (attempted) await restoreBatch();
    busy = liveBusy = false;
    render();
  }
});
byId('send').addEventListener('click', () => void sendBatch(drafts.filter((draft) => draft.state === 'Approved' && canApprove(draft))));
byId('reload-batch').addEventListener('click', async () => {
  if (saveError && ready && !await confirmAction('Reload saved batch?', 'Unsaved edits will be discarded.', 'Reload batch')) return;
  window.location.reload();
});
byId('reset-simulation').addEventListener('click', () => {
  if (busy || writes || saveError || !batchIdentity.batch_id) return;
  for (const draft of drafts.filter(isSimulatedOutcome)) {
    draft.state = 'Review';
    draft.attempts = 0;
    draft.simulated_at = undefined;
  }
  receipt = drafts.some(draft => !!draft.live_result);
  render();
  void persist();
});
byId('reset').addEventListener('click', () => {
  drafts = makeDrafts();
  [selected] = drafts;
  receipt = false;
  byId('parked').checked = false;
  render();
  void persist();
});
for (const id of ['retry-save', 'retry-editor-save']) {
  byId(id).addEventListener('click', async () => {
    await persist();
    renderEditor(false);
  });
}

async function restoreBatch(snapshot) {
  try {
    const saved = storage.accept(snapshot ?? await storage.latest());
    const { batch_id, campaign_id } = saved ?? {};
    batchIdentity = { batch_id, campaign_id };
    drafts = saved?.drafts ?? makeDrafts();
    receipt = saved?.receipt ?? false;
    const interrupted = drafts.filter((draft) => draft.state === 'Sending');
    for (const draft of interrupted) {
      draft.state = 'Needs check';
      draft.simulated_at = undefined;
    }
    if (interrupted.length) receipt = true;
    selected = visibleDrafts()[0];
    ready = true;
    render();
    if (!saved || interrupted.length) await persist();
  } catch (error) {
    saveError = String(error);
    renderStatus();
  }
}
window.addEventListener('focus', () => void checkForImportedBatch());
window.addEventListener('scheduled-change', () => void checkForImportedBatch());
window.setInterval(() => void checkForImportedBatch(), 10_000);
for (const dialog of document.querySelectorAll('dialog')) {
  dialog.addEventListener('close', () => void checkForImportedBatch());
}
render();
void restoreBatch();
