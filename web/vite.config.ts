import { defineConfig } from 'vitest/config';
import vue from '@vitejs/plugin-vue';
import { cupDataPlugin } from './src/plugins/cupDataPlugin';

export default defineConfig({
  plugins: [vue(), cupDataPlugin()],
  test: {
    environment: 'jsdom',
    include: ['tests/**/*.test.ts'],
  },
});
