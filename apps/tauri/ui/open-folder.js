// Shared UI handling for every "Open folder" button. Never silently drops a failure.
(function (root, factory) {
  const api = factory();
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else root.openFolderUi = api;
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  function errorText(err) {
    if (!err) return '';
    return String(err instanceof Error ? err.message : err).trim();
  }

  function createOpenFolderHandler({ showFolder, copyText, ui, notify }) {
    let currentPath = '';

    function hideError() {
      currentPath = '';
      if (ui && ui.banner) ui.banner.hidden = true;
    }

    function showError(path, err) {
      currentPath = path || '';
      if (!ui || !ui.banner) return;
      const detail = errorText(err);
      if (ui.message) {
        ui.message.textContent = currentPath
          ? (detail ? `Could not open folder (${detail}).` : 'Could not open folder.')
          : 'No folder path is available.';
      }
      if (ui.path) {
        ui.path.textContent = currentPath;
        ui.path.hidden = !currentPath;
        if (ui.path.title !== undefined) ui.path.title = currentPath;
      }
      if (ui.copyBtn) {
        ui.copyBtn.hidden = !currentPath;
        ui.copyBtn.textContent = 'Copy path';
        ui.copyBtn.disabled = false;
      }
      ui.banner.hidden = false;
    }

    async function copyCurrent() {
      if (!currentPath) return false;
      try {
        await copyText(currentPath);
        if (ui && ui.copyBtn) ui.copyBtn.textContent = 'Copied';
        if (notify) notify('Path copied.');
        return true;
      } catch (e) {
        if (ui && ui.copyBtn) ui.copyBtn.textContent = 'Copy failed';
        if (notify) notify(`Could not copy path: ${errorText(e)}`);
        return false;
      }
    }

    if (ui && ui.copyBtn) ui.copyBtn.onclick = copyCurrent;
    if (ui && ui.dismissBtn) ui.dismissBtn.onclick = hideError;

    async function open(path) {
      if (!path) {
        showError('', 'no path');
        return false;
      }
      try {
        await showFolder(path);
        hideError();
        return true;
      } catch (e) {
        showError(path, e);
        return false;
      }
    }

    return { open, hideError, showError, copyCurrent };
  }

  return { createOpenFolderHandler };
});
