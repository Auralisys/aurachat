// Transient notices share one snackbar, bottom center of the conversation column.
// A source only clears its own message, so a browser event never hides a composer notice.
const snackbarBox = document.getElementById('snackbar'), snackbarLabel = document.getElementById('snackbar-text');
let snackbarTimer = 0;

function snackbarText(source) { return !snackbarBox.hidden && snackbarBox.dataset.source === source ? snackbarLabel.textContent : ''; }

function armSnackbar(ms) {
  clearTimeout(snackbarTimer);
  snackbarTimer = setTimeout(hideSnackbar, ms);
}

function hideSnackbar(source) {
  if (source && snackbarBox.dataset.source !== source) return;
  clearTimeout(snackbarTimer);
  snackbarBox.hidden = true;snackbarLabel.textContent = '';
}

function showSnackbar(message = '', source = 'app') {
  if (!message) {hideSnackbar(source);return;}
  snackbarLabel.textContent = message;snackbarBox.dataset.source = source;snackbarBox.hidden = false;
  // Center on the composer column; the side panel may hide the chat entirely, so fall back to .main, then the viewport.
  const anchor = ['.composer', '.main'].map(sel => document.querySelector(sel).getBoundingClientRect()).find(rect => rect.width), width = snackbarBox.offsetWidth;
  const center = anchor ? anchor.left + anchor.width / 2 : innerWidth / 2;
  snackbarBox.style.left = `${Math.round(Math.max(16, Math.min(center - width / 2, innerWidth - width - 16)))}px`;
  armSnackbar(Math.min(9000, Math.max(4000, 2500 + 50 * message.length)));
}

// Hovering or focusing a notice keeps it on screen.
const resumeSnackbar = () => {if (!snackbarBox.hidden) armSnackbar(2500);};
snackbarBox.addEventListener('pointerenter', () => clearTimeout(snackbarTimer));
snackbarBox.addEventListener('focusin', () => clearTimeout(snackbarTimer));
snackbarBox.addEventListener('pointerleave', resumeSnackbar);
snackbarBox.addEventListener('focusout', resumeSnackbar);
document.getElementById('snackbar-close').addEventListener('click', () => hideSnackbar());
