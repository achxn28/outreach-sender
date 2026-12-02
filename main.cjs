const { app, BrowserWindow, shell } = require('electron');
const path = require('node:path');

app.setName('Outreach Sender');

function openWindow() {
  const window = new BrowserWindow({
    width: 1280,
    height: 820,
    minWidth: 460,
    minHeight: 520,
    backgroundColor: '#181817',
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false }
  });
  window.webContents.on('will-navigate', (event) => event.preventDefault());
  window.webContents.setWindowOpenHandler(({ url }) => {
    if (new URL(url).origin === 'https://example.org') void shell.openExternal(url);
    return { action: 'deny' };
  });
  window.loadFile(path.join(__dirname, 'src', 'index.html'));
}

app.whenReady().then(() => {
  openWindow();
  app.on('activate', () => {
    if (!BrowserWindow.getAllWindows().length) openWindow();
  });
});
app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit();
});
