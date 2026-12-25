import { defineConfig } from 'vitest/config';
import react, { reactCompilerPreset } from '@vitejs/plugin-react';
import babel from '@rolldown/plugin-babel';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath, URL } from 'node:url';

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(({ command, mode }) => {
  const isDemoBuild = mode === 'demo';

  // A demo build would embed development fixtures in a distributable artifact.
  // Fail before compilation rather than relying on a convention in CI or Tauri.
  if (command === 'build' && isDemoBuild) {
    throw new Error(
      'Demo mode is development-only. Use `pnpm dev:demo`, never `vite build --mode demo`.',
    );
  }

  const demoModule = (name: string) =>
    fileURLToPath(
      new URL(
        isDemoBuild ? `./src/demo/${name}.ts` : `./src/demo/runtime/${name}.disabled.ts`,
        import.meta.url,
      ),
    );

  return {
    // React Compiler auto-memoizes components. Files that call the TanStack
    // virtualizer opt out with a file-level `'use no memo'` (its API returns
    // unstable function identities the compiler cannot reason about).
    plugins: [react(), babel({ presets: [reactCompilerPreset()] }), tailwindcss()],
    define: {
      'import.meta.env.VITE_APP_MODE': JSON.stringify(isDemoBuild ? 'demo' : 'app'),
    },
    resolve: {
      alias: [
        { find: '@/demo/bootstrap', replacement: demoModule('bootstrap') },
        { find: '@/demo/commands', replacement: demoModule('commands') },
        { find: '@/demo/dashboard', replacement: demoModule('dashboard') },
        { find: '@/demo/game', replacement: demoModule('game') },
        { find: '@', replacement: fileURLToPath(new URL('./src', import.meta.url)) },
      ],
    },
    ...(command === 'serve' && !process.env.VITEST
      ? {
          optimizeDeps: {
            include: [
              'react',
              'react-dom',
              'react-router-dom',
              '@tanstack/react-query',
              'lucide-react',
              'i18next',
              'react-i18next',
              'zustand',
            ],
          },
        }
      : {}),
    // CSS transformation is handled automatically by @tailwindcss/vite
    // using the lightningcss version enforced in pnpm.overrides.
    build: {
      chunkSizeWarningLimit: 1000,
      rolldownOptions: {
        input: {
          main: fileURLToPath(new URL('./index.html', import.meta.url)),
          'hotkey-notice': fileURLToPath(new URL('./hotkey-notice.html', import.meta.url)),
        },
        checks: {
          pluginTimings: false,
        },
      },
    },

    // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
    //
    // 1. prevent Vite from obscuring rust errors
    clearScreen: false,

    // Vitest Configuration
    test: {
      globals: true,
      environment: 'jsdom',
      pool: 'forks',
      maxWorkers: 2,
      setupFiles: './src/tests/setupTests.ts',
      include: ['src/**/*.{test,spec}.{ts,tsx}', 'scripts/**/*.test.ts'],
      css: true,
    },

    // 2. tauri expects a fixed port, fail if that port is not available
    server: {
      port: 1420,
      strictPort: true,
      host: host || false,
      hmr: host
        ? {
            protocol: 'ws',
            host,
            port: 1421,
          }
        : undefined,
      watch: {
        // 3. tell Vite to ignore watching `src-tauri`
        ignored: ['**/src-tauri/**'],
      },
    },
  };
});
