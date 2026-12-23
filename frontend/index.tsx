import React from 'react';
import ReactDOM from 'react-dom/client';
import './index.css';
import App from './App';
import { BrowserRouter } from 'react-router-dom';
import { applyStoredAccent } from './lib/accent';
import { hydrateFromStorage } from './services/authTokens';
import { installAuthFetch } from './services/apiFetch';
import { loadRelayClientConfig } from './services/relayClient';
import { syncRelayServiceWorker } from './services/relayServiceWorker';
import { startMemoryReminders } from '@/services/memoryReminders';
import { AuthGate } from './components/auth/AuthGate';

const rootElement = document.getElementById('root');
if (!rootElement) {
  throw new Error("Could not find root element to mount to");
}

applyStoredAccent();
// Before the first component renders, so no request goes out unqualified.
hydrateFromStorage();
installAuthFetch();
// Re-sync the service worker with an active relay config on every page load.
void syncRelayServiceWorker(loadRelayClientConfig());

const root = ReactDOM.createRoot(rootElement);
root.render(
  <React.StrictMode>
    <AuthGate>
      <BrowserRouter>
        <App />
      </BrowserRouter>
    </AuthGate>
  </React.StrictMode>
);

// Gentle, opt-in reminders for today's memory (off until the user turns them on).
startMemoryReminders();
