import { createRoot } from 'react-dom/client';
import { HubApp } from './components/HubApp';
import { disableNativeContentDrag } from './host.js';
import './rail.css';

disableNativeContentDrag();

const container = document.getElementById('desktop-rail');
if (container) createRoot(container).render(<HubApp />);
