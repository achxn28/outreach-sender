const byId = (id) => document.getElementById(id);
const dialog = byId('gmail-account');
const controls = ['refresh', 'connect', 'verify', 'test', 'forget'];
let account;
let busy = false;

function render() {
  byId('gmail-connect').hidden = !account?.configured;
  byId('gmail-connect').textContent = account?.email ? 'Reconnect Gmail' : 'Connect Gmail';
  byId('gmail-verify').hidden = !account?.email;
  byId('gmail-test').hidden = !account?.email;
  byId('gmail-forget').hidden = !account?.email;
  byId('gmail-config-path').hidden = !account || account.configured;
  byId('gmail-config-path').textContent = account?.config_path ?? '';
  for (const control of controls) byId(`gmail-${control}`).disabled = busy;
}

async function perform(command, during, describe, args) {
  if (busy) return;
  busy = true;
  byId('gmail-status').textContent = during;
  render();
  try {
    account = await window.__TAURI__.core.invoke(command, args);
    byId('gmail-status').textContent = describe(account);
  } catch (error) {
    byId('gmail-status').textContent = String(error);
  } finally {
    busy = false;
    render();
  }
}

const describeStatus = ({ email, configured }) => {
  if (email) return `Saved account: ${email}`;
  if (configured) return 'Desktop OAuth client found. Connect Gmail to continue.';
  return 'Copy your Google Desktop app client JSON to this location, then reload setup.';
};

const refresh = () => perform('gmail_status', 'Checking setup…', describeStatus);

byId('gmail-open').addEventListener('click', () => {
  dialog.showModal();
  void refresh();
});
byId('gmail-close').addEventListener('click', () => dialog.close());
byId('gmail-refresh').addEventListener('click', refresh);
byId('gmail-connect').addEventListener('click', () => void perform(
  'gmail_connect', 'Complete Google sign-in in your browser.', describeStatus
));
byId('gmail-verify').addEventListener('click', () => void perform(
  'gmail_verify', 'Verifying the saved account…', ({ email }) => `Verified: ${email}`
));
byId('gmail-test').addEventListener('click', () => {
  const email = account?.email;
  if (!email || !window.confirm(`Send one real test email from and to ${email}? The subject will be “Outreach Sender connection test”.`)) return;
  void perform('gmail_test_send', 'Sending the Gmail test email…',
    ({ email, test_message_id }) => `Gmail accepted the test email to ${email}. Message ID: ${test_message_id}`,
    { expectedEmail: email });
});
byId('gmail-forget').addEventListener('click', () => {
  if (window.confirm('Remove the saved Gmail account from this Mac?')) {
    void perform('gmail_forget', 'Removing the saved account…', describeStatus);
  }
});
