import React from 'react';
import ReactDOM from 'react-dom/client';
import type { Root } from 'react-dom/client';
import { BrowserRouter } from 'react-router-dom';
import { QueryClientProvider } from '@tanstack/react-query';
import { ErrorBoundary } from '@/shared/ui/components/ui/ErrorBoundary';
import '@/shared/i18n/config'; // Initialize i18n early
import { queryClient } from '@/shared/lib/queryClient';
import App from './App.tsx';
import { getRootComponent } from '@/demo/bootstrap';
import './App.css';
import { isEditableKeyboardTarget } from '@/shared/lib/isEditableTarget';
import { reportFrontendError } from '@/shared/lib/telemetry';
import { bindSplashWindowControls } from '@/shared/lib/bindSplashWindowControls';

if (typeof performance !== 'undefined') {
  performance.mark('emmm:boot_start');
}

bindSplashWindowControls();

// eslint-disable-next-line react-refresh/only-export-components
const IngameOverlayPage = React.lazy(() =>
  import('@/pages/ingame-overlay').then((m) => ({ default: m.IngameOverlayPage })),
);

const isIngameOverlayWindow =
  typeof window !== 'undefined' &&
  new URLSearchParams(window.location.search).get('window') === 'ingame-overlay';

const RootComponent = isIngameOverlayWindow ? IngameOverlayPage : getRootComponent(App);

// Handlers are registered once per page lifetime; Vite HMR re-evaluates this module and would
// otherwise stack duplicates (one error => several crash prompts).
type GlobalHandlerWindow = Window & { __emmmGlobalHandlers?: AbortController };
const handlerWindow = window as GlobalHandlerWindow;
handlerWindow.__emmmGlobalHandlers?.abort();
const globalHandlers = new AbortController();
handlerWindow.__emmmGlobalHandlers = globalHandlers;
if (import.meta.hot) {
  import.meta.hot.dispose(() => globalHandlers.abort());
}

// Disable native browser context menu so Radix context menus work in Tauri WebView
document.addEventListener(
  'contextmenu',
  (e) => {
    // Keep the native menu wherever text can be typed so copy/paste works.
    if (isEditableKeyboardTarget(e.target)) return;
    e.preventDefault();
  },
  { signal: globalHandlers.signal },
);

window.addEventListener(
  'error',
  (event) => {
    reportFrontendError(event.error ?? event.message, 'window_error', { promptUser: true });
  },
  { signal: globalHandlers.signal },
);

window.addEventListener(
  'unhandledrejection',
  (event) => {
    reportFrontendError(event.reason, 'unhandled_rejection', { promptUser: true });
  },
  { signal: globalHandlers.signal },
);

type RootWindow = Window & { __emmmReactRoot?: Root };

const rootContainer = document.getElementById('root') as HTMLElement;
const rootWindow = window as RootWindow;
const root =
  rootWindow.__emmmReactRoot ??
  ReactDOM.createRoot(rootContainer, {
    onUncaughtError: (error) => reportFrontendError(error, 'react_render', { promptUser: true }),
  });

rootWindow.__emmmReactRoot = root;

root.render(
  <React.StrictMode>
    <ErrorBoundary>
      <QueryClientProvider client={queryClient}>
        <BrowserRouter>
          <React.Suspense fallback={null}>
            <RootComponent />
          </React.Suspense>
        </BrowserRouter>
      </QueryClientProvider>
    </ErrorBoundary>
  </React.StrictMode>,
);
