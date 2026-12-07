import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  base: '/console/',
  plugins: [react()],
  server: {
    port: 5174,
    proxy: {
      '/api/v1': 'http://127.0.0.1:8080',
    },
  },
});
