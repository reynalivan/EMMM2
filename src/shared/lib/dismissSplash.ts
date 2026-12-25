/** Duration of the splash fade-out; must match the transition in `index.html`. */
const SPLASH_FADE_MS = 200;

/** Remove the static boot splash once the selected React entry point is ready. */
export function dismissSplash() {
  const splash = document.getElementById('splash');
  if (!splash) return;

  try {
    if (typeof performance !== 'undefined') {
      performance.mark('emmm:splash_dismissed');
      performance.measure(
        'emmm:boot_to_splash_dismiss',
        'emmm:boot_start',
        'emmm:splash_dismissed',
      );
    }
  } catch {
    // Missing boot_start mark in isolated tests is harmless.
  }

  splash.classList.add('is-done');
  window.setTimeout(() => splash.remove(), SPLASH_FADE_MS);
}
