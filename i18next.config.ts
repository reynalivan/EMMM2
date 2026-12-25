import { defineConfig } from 'i18next-cli';

export default defineConfig({
  locales: ['en', 'id', 'zh', 'ko', 'ja'],
  extract: {
    input: ['src/**/*.{ts,tsx}'],
    ignore: [
      'src/**/*.test.{ts,tsx}',
      'src/testing/**',
      'src/shared/i18n/locales/**',
      'src-tauri/**',
      'tests/**',
      'dist/**',
      'node_modules/**',
    ],
    output: 'src/shared/i18n/locales/{{language}}/{{namespace}}.json',
    defaultNS: 'common',
    nsSeparator: ':',
    keySeparator: '.',
    functions: ['t', '*.t', 'i18next.t'],
    transComponents: ['Trans', 'Translation'],
    useTranslationNames: ['useTranslation'],
  },
});
