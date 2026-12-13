import { createVaporApp, vaporInteropPlugin } from 'vue';
import { createPinia } from 'pinia';
import App from './App.vue';
import { showWindow } from './api/window';
import './theme/app.css';

const app = createVaporApp(App);
// Library components that aren't written for Vapor yet render through the
// interop layer.
app.use(vaporInteropPlugin);
app.use(createPinia());
app.mount('#app');

void showWindow();
