const DIALOGS = '[role="dialog"], [role="alertdialog"]';

let opener: HTMLElement | null = null;

function remember(event: Event) {
  const target = event.target;
  if (!(target instanceof HTMLElement) || target.closest(DIALOGS)) return;
  const control = target.closest<HTMLElement>('a, button, input, select, textarea, [tabindex]');
  if (control) opener = control;
}

document.addEventListener('focusin', remember);
document.addEventListener('click', remember, true);

export function returnFocus(event: Event) {
  if (!opener?.isConnected) return;
  event.preventDefault();
  opener.focus();
}

export function dialogOpen(): boolean {
  return document.querySelector(DIALOGS) !== null;
}
