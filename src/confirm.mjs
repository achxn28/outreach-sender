export function confirmAction(title, message, actionLabel) {
  const dialog = document.getElementById('confirm-action');
  if (dialog.open) return Promise.resolve(false);

  document.getElementById('confirm-title').textContent = title;
  document.getElementById('confirm-message').textContent = message;
  document.getElementById('confirm-submit').textContent = actionLabel;
  dialog.returnValue = '';
  return new Promise(resolve => {
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'confirm'), { once: true });
    dialog.showModal();
  });
}
