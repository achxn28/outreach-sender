const byId = id => document.getElementById(id);
const dialog = byId('prepare-batch');
const status = byId('prepare-status');
const prompt = byId('prepare-prompt');
const generate = byId('prepare-run');

byId('prepare-open').addEventListener('click', () => dialog.showModal());
byId('prepare-close').addEventListener('click', () => dialog.close());
byId('prepare-form').addEventListener('submit', async event => {
  event.preventDefault();
  generate.disabled = true;
  byId('prepare-result').hidden = true;
  status.textContent = 'Checking the workbook and outreach history…';
  try {
    const result = await window.__TAURI__.core.invoke('prepare_batch', {
      limit: Number(byId('prepare-limit').value),
      background: byId('prepare-background').value,
    });
    prompt.value = result.prompt;
    byId('prepare-result').hidden = !result.count;
    status.textContent = result.count
      ? `${result.count} leads ready. Paste the prompt into Codex with this project open.`
      : 'No eligible leads with a name and work email were found.';
  } catch (error) {
    status.textContent = String(error);
  } finally {
    generate.disabled = false;
  }
});

byId('prepare-background').value = localStorage.getItem('outreach-sender-facts') ?? '';
byId('prepare-background').addEventListener('input', event => {
  localStorage.setItem('outreach-sender-facts', event.target.value);
});

byId('prepare-copy').addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(prompt.value);
    status.textContent = 'Prompt copied.';
  } catch {
    prompt.focus();
    prompt.select();
    status.textContent = 'Press Command+C to copy the selected prompt.';
  }
});
