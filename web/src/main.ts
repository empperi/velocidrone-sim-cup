import { createApp } from 'vue';
import { discoverHostingRtdbUrl } from './adapters/firebaseHostingConfig';
import App from './App.vue';
import { createAppRouter } from './router';
import './style.css';
import './overlay/overlay.css';

async function bootstrap(): Promise<void> {
  const discoveredRtdbUrl = await discoverHostingRtdbUrl({
    search: window.location.search,
    hostname: window.location.hostname || '127.0.0.1',
    envRtdbUrl: import.meta.env.VITE_FIREBASE_RTDB_URL,
  });
  const app = createApp(App, { defaultRtdbUrl: discoveredRtdbUrl ?? undefined });
  app.use(createAppRouter());
  app.mount('#app');
}

void bootstrap();
