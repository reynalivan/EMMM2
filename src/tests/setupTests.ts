import '@testing-library/jest-dom';
import { vi } from 'vitest';
import React from 'react';
import browserEn from '../shared/i18n/locales/en/browser.json';
import collectionsEn from '../shared/i18n/locales/en/collections.json';
import commonEn from '../shared/i18n/locales/en/common.json';
import dashboardEn from '../shared/i18n/locales/en/dashboard.json';
import folderGridEn from '../shared/i18n/locales/en/folder_grid.json';
import gridEn from '../shared/i18n/locales/en/grid.json';
import layoutEn from '../shared/i18n/locales/en/layout.json';
import objectsEn from '../shared/i18n/locales/en/objects.json';
import onboardingEn from '../shared/i18n/locales/en/onboarding.json';
import previewEn from '../shared/i18n/locales/en/preview.json';
import scannerEn from '../shared/i18n/locales/en/scanner.json';
import settingsEn from '../shared/i18n/locales/en/settings.json';
import welcomeEn from '../shared/i18n/locales/en/welcome.json';
import modInboxEn from '../shared/i18n/locales/en/mod_inbox.json';
import discoverEn from '../shared/i18n/locales/en/discover.json';
import historyEn from '../shared/i18n/locales/en/history.json';

// Mock Tauri API globally
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  convertFileSrc: vi.fn((path: string) => path),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
  emit: vi.fn(),
}));

// NOTE: there is deliberately no global mock of `src/shared/api/tauri/bindings`
// here. Tests that need `commands` stubbed mock `@/shared/api/tauri/bindings`
// themselves — a global stub would silently absorb calls the test meant to assert on.

// Mock lucide-react dynamically
vi.mock('lucide-react', async (importOriginal) => {
  const actual = await importOriginal<typeof import('lucide-react')>();
  const mockExports: Record<string, unknown> = { ...actual };
  for (const key in actual) {
    if (key === 'default' || key === '__esModule') continue;
    mockExports[key] = () =>
      React.createElement('span', { 'data-testid': `icon-${key.toLowerCase()}` });
  }
  return mockExports;
});

vi.mock('@tauri-apps/plugin-log', () => ({
  info: vi.fn(),
  warn: vi.fn(),
  error: vi.fn(),
  trace: vi.fn(),
  debug: vi.fn(),
  attachConsole: vi.fn(),
}));

// Mock ResizeObserver for JSDOM
class ResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

window.ResizeObserver = ResizeObserver;

// Mock matchMedia for JSDOM
Object.defineProperty(window, 'matchMedia', {
  writable: true,
  value: vi.fn().mockImplementation((query) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: vi.fn(), // deprecated
    removeListener: vi.fn(), // deprecated
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  })),
});

// Mock HTMLDialogElement for JSDOM
if (typeof HTMLDialogElement !== 'undefined') {
  HTMLDialogElement.prototype.show = vi.fn(function mock(this: HTMLDialogElement) {
    this.open = true;
  });
  HTMLDialogElement.prototype.showModal = vi.fn(function mock(this: HTMLDialogElement) {
    this.open = true;
  });
  HTMLDialogElement.prototype.close = vi.fn(function mock(this: HTMLDialogElement) {
    this.open = false;
  });
}

type TranslationNode =
  | string
  | number
  | boolean
  | null
  | TranslationNode[]
  | { readonly [key: string]: TranslationNode };

type TranslationOptions = Record<string, string | number | boolean | null | undefined>;
type NamespaceInput = string | readonly string[] | undefined;

const englishResources: Record<string, TranslationNode> = {
  browser: browserEn,
  discover: discoverEn,
  collections: collectionsEn,
  common: commonEn,
  dashboard: dashboardEn,
  folder_grid: folderGridEn,
  grid: gridEn,
  layout: layoutEn,
  objects: objectsEn,
  onboarding: onboardingEn,
  preview: previewEn,
  scanner: scannerEn,
  settings: settingsEn,
  welcome: welcomeEn,
  mod_inbox: modInboxEn,
  history: historyEn,
};

function normalizeNamespaces(namespace: NamespaceInput): string[] {
  if (Array.isArray(namespace)) {
    return [...namespace];
  }

  if (typeof namespace === 'string' && namespace.length > 0) {
    return [namespace];
  }

  return ['common'];
}

function resolveTranslationPath(resource: TranslationNode, path: string): string | null {
  const value = path.split('.').reduce<TranslationNode | undefined>((current, segment) => {
    if (!current || typeof current !== 'object' || Array.isArray(current)) {
      return undefined;
    }

    return current[segment];
  }, resource);

  if (typeof value === 'string') {
    return value;
  }

  if (typeof value === 'number' || typeof value === 'boolean') {
    return String(value);
  }

  return null;
}

function interpolateTranslation(text: string, options: TranslationOptions | undefined): string {
  if (!options) {
    return text;
  }

  return text.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (match, key: string) => {
    const value = options[key];
    return value === undefined || value === null ? match : String(value);
  });
}

function candidateKeys(key: string, options: TranslationOptions | undefined): string[] {
  if (typeof options?.count === 'number' && options.count === 1) {
    return [`${key}_one`, key];
  }

  if (typeof options?.count === 'number' && options.count !== 1) {
    return [`${key}_other`, `${key}_plural`, key];
  }

  return [key];
}

function translateKey(
  key: string,
  namespaces: readonly string[],
  options?: TranslationOptions,
): string {
  const separatorIndex = key.indexOf(':');
  const explicitNamespace = separatorIndex >= 0 ? key.slice(0, separatorIndex) : null;
  const explicitKey = separatorIndex >= 0 ? key.slice(separatorIndex + 1) : key;
  const searchNamespaces = explicitNamespace
    ? [explicitNamespace]
    : [...namespaces, 'common', ...Object.keys(englishResources)];

  for (const namespace of searchNamespaces) {
    const resource = englishResources[namespace];
    if (!resource) {
      continue;
    }

    for (const candidateKey of candidateKeys(explicitKey, options)) {
      const value = resolveTranslationPath(resource, candidateKey);
      if (value !== null) {
        return interpolateTranslation(value, options);
      }
    }
  }

  return key;
}

// Mock react-i18next with English resources so component tests assert user-facing copy.
vi.mock('react-i18next', () => ({
  useTranslation: (namespace?: NamespaceInput) => ({
    t: (key: string, options?: TranslationOptions) =>
      translateKey(key, normalizeNamespaces(namespace), options),
    i18n: {
      changeLanguage: () => Promise.resolve(),
      language: 'en',
    },
  }),
  initReactI18next: {
    type: '3rdParty',
    init: () => {},
  },
  Trans: ({
    i18nKey,
    values,
    children,
  }: {
    i18nKey?: string;
    values?: TranslationOptions;
    children?: React.ReactNode;
  }) =>
    React.createElement(
      React.Fragment,
      null,
      children ?? translateKey(i18nKey ?? '', ['common'], values),
    ),
}));

type MockMotionProps = {
  children?: React.ReactNode;
  layout?: unknown;
} & Record<string, unknown>;

function createMockMotionElement(tag: string) {
  return ({ children, layout: _layout, ...props }: MockMotionProps) =>
    React.createElement(tag, props, children);
}

// Mock motion/react to avoid animation issues in jsdom
vi.mock('motion/react', () => ({
  motion: {
    div: createMockMotionElement('div'),
    aside: createMockMotionElement('aside'),
    button: createMockMotionElement('button'),
    label: createMockMotionElement('label'),
    span: createMockMotionElement('span'),
    h1: createMockMotionElement('h1'),
    h2: createMockMotionElement('h2'),
    p: createMockMotionElement('p'),
    section: createMockMotionElement('section'),
    article: createMockMotionElement('article'),
    ul: createMockMotionElement('ul'),
    li: createMockMotionElement('li'),
    path: createMockMotionElement('path'),
    circle: createMockMotionElement('circle'),
    stop: createMockMotionElement('stop'),
    svg: createMockMotionElement('svg'),
  },
  AnimatePresence: ({ children }: { children: React.ReactNode }) => children,
  useAnimation: () => ({
    start: vi.fn(),
    stop: vi.fn(),
  }),
  useReducedMotion: () => false,
  LayoutGroup: ({ children }: { children: React.ReactNode }) => children,
  Reorder: {
    Group: createMockMotionElement('div'),
    Item: createMockMotionElement('div'),
  },
}));

vi.mock('quick-liquid/react', () => ({
  LiquidGlass: ({ children, className }: { children?: React.ReactNode; className?: string }) =>
    React.createElement('div', { className }, children),
}));
