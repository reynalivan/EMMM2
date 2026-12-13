import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import LanguageDetector from 'i18next-browser-languagedetector';

// Import resources
import commonEn from '../../shared/i18n/locales/en/common.json';
import welcomeEn from '../../shared/i18n/locales/en/welcome.json';
import onboardingEn from '../../shared/i18n/locales/en/onboarding.json';
import dashboardEn from '../../shared/i18n/locales/en/dashboard.json';
import gridEn from '../../shared/i18n/locales/en/grid.json';
import objectsEn from '../../shared/i18n/locales/en/objects.json';
import browserEn from '../../shared/i18n/locales/en/browser.json';
import scannerEn from '../../shared/i18n/locales/en/scanner.json';
import collectionsEn from '../../shared/i18n/locales/en/collections.json';
import settingsEn from '../../shared/i18n/locales/en/settings.json';
import folderGridEn from '../../shared/i18n/locales/en/folder_grid.json';
import previewEn from '../../shared/i18n/locales/en/preview.json';
import layoutEn from '../../shared/i18n/locales/en/layout.json';
import matchWizardEn from '../../shared/i18n/locales/en/match_wizard.json';
import modInboxEn from '../../shared/i18n/locales/en/mod_inbox.json';

const resources = {
  en: {
    common: commonEn,
    welcome: welcomeEn,
    onboarding: onboardingEn,
    dashboard: dashboardEn,
    grid: gridEn,
    objects: objectsEn,
    browser: browserEn,
    scanner: scannerEn,
    collections: collectionsEn,
    settings: settingsEn,
    folder_grid: folderGridEn,
    preview: previewEn,
    layout: layoutEn,
    match_wizard: matchWizardEn,
    mod_inbox: modInboxEn,
  },
};

type DynamicLocale = 'id' | 'zh';

const LOCALE_LOADERS: Record<
  DynamicLocale,
  () => Promise<Record<string, Record<string, unknown>>>
> = {
  id: async () => {
    const [
      common,
      welcome,
      onboarding,
      dashboard,
      grid,
      objects,
      browser,
      scanner,
      collections,
      settings,
      folder_grid,
      preview,
      layout,
      match_wizard,
      mod_inbox,
    ] = await Promise.all([
      import('../../shared/i18n/locales/id/common.json'),
      import('../../shared/i18n/locales/id/welcome.json'),
      import('../../shared/i18n/locales/id/onboarding.json'),
      import('../../shared/i18n/locales/id/dashboard.json'),
      import('../../shared/i18n/locales/id/grid.json'),
      import('../../shared/i18n/locales/id/objects.json'),
      import('../../shared/i18n/locales/id/browser.json'),
      import('../../shared/i18n/locales/id/scanner.json'),
      import('../../shared/i18n/locales/id/collections.json'),
      import('../../shared/i18n/locales/id/settings.json'),
      import('../../shared/i18n/locales/id/folder_grid.json'),
      import('../../shared/i18n/locales/id/preview.json'),
      import('../../shared/i18n/locales/id/layout.json'),
      import('../../shared/i18n/locales/id/match_wizard.json'),
      import('../../shared/i18n/locales/id/mod_inbox.json'),
    ]);
    return {
      common: common.default,
      welcome: welcome.default,
      onboarding: onboarding.default,
      dashboard: dashboard.default,
      grid: grid.default,
      objects: objects.default,
      browser: browser.default,
      scanner: scanner.default,
      collections: collections.default,
      settings: settings.default,
      folder_grid: folder_grid.default,
      preview: preview.default,
      layout: layout.default,
      match_wizard: match_wizard.default,
      mod_inbox: mod_inbox.default,
    };
  },
  zh: async () => {
    const [
      common,
      welcome,
      onboarding,
      dashboard,
      grid,
      objects,
      browser,
      scanner,
      collections,
      settings,
      folder_grid,
      preview,
      layout,
      match_wizard,
      mod_inbox,
    ] = await Promise.all([
      import('../../shared/i18n/locales/zh/common.json'),
      import('../../shared/i18n/locales/zh/welcome.json'),
      import('../../shared/i18n/locales/zh/onboarding.json'),
      import('../../shared/i18n/locales/zh/dashboard.json'),
      import('../../shared/i18n/locales/zh/grid.json'),
      import('../../shared/i18n/locales/zh/objects.json'),
      import('../../shared/i18n/locales/zh/browser.json'),
      import('../../shared/i18n/locales/zh/scanner.json'),
      import('../../shared/i18n/locales/zh/collections.json'),
      import('../../shared/i18n/locales/zh/settings.json'),
      import('../../shared/i18n/locales/zh/folder_grid.json'),
      import('../../shared/i18n/locales/zh/preview.json'),
      import('../../shared/i18n/locales/zh/layout.json'),
      import('../../shared/i18n/locales/zh/match_wizard.json'),
      import('../../shared/i18n/locales/zh/mod_inbox.json'),
    ]);
    return {
      common: common.default,
      welcome: welcome.default,
      onboarding: onboarding.default,
      dashboard: dashboard.default,
      grid: grid.default,
      objects: objects.default,
      browser: browser.default,
      scanner: scanner.default,
      collections: collections.default,
      settings: settings.default,
      folder_grid: folder_grid.default,
      preview: preview.default,
      layout: layout.default,
      match_wizard: match_wizard.default,
      mod_inbox: mod_inbox.default,
    };
  },
};

const loadedLocales = new Set<string>(['en']);
const inFlightLoads = new Map<DynamicLocale, Promise<void>>();

export async function ensureLocaleLoaded(language: string): Promise<void> {
  const normalized = language.split('-')[0] as DynamicLocale;
  if (normalized !== 'id' && normalized !== 'zh') return;
  if (loadedLocales.has(normalized)) return;

  const existing = inFlightLoads.get(normalized);
  if (existing) return existing;

  const loadPromise = (async () => {
    const bundles = await LOCALE_LOADERS[normalized]();
    for (const [namespace, bundle] of Object.entries(bundles)) {
      i18n.addResourceBundle(normalized, namespace, bundle, true, true);
    }
    loadedLocales.add(normalized);
  })().finally(() => {
    inFlightLoads.delete(normalized);
  });

  inFlightLoads.set(normalized, loadPromise);
  return loadPromise;
}

export async function changeAppLanguage(language: string): Promise<void> {
  await ensureLocaleLoaded(language);
  await i18n.changeLanguage(language);
}

i18n
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    resources,
    fallbackLng: 'en',
    debug: false,
    react: {
      bindI18nStore: 'added',
    },
    interpolation: {
      escapeValue: false,
    },
    ns: [
      'common',
      'welcome',
      'onboarding',
      'layout',
      'dashboard',
      'grid',
      'objects',
      'browser',
      'scanner',
      'collections',
      'settings',
      'folder_grid',
      'preview',
      'match_wizard',
      'mod_inbox',
    ],
    defaultNS: 'common',
  });

i18n.on('languageChanged', (lng) => {
  ensureLocaleLoaded(lng).catch((error) => {
    console.error(`Failed to load locale bundle for ${lng}:`, error);
  });
});

if (i18n.language) {
  ensureLocaleLoaded(i18n.language).catch((error) => {
    console.error(`Failed to load initial locale bundle for ${i18n.language}:`, error);
  });
}

export const namespaces = [
  'common',
  'welcome',
  'onboarding',
  'layout',
  'dashboard',
  'grid',
  'objects',
  'browser',
  'scanner',
  'collections',
  'settings',
  'folder_grid',
  'preview',
  'match_wizard',
  'mod_inbox',
] as const;

export default i18n;
