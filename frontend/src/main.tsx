import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import './styles/providers.css'
import App from './App.tsx'
import { applyTheme, getCurrentTheme } from './lib/settings'

applyTheme(getCurrentTheme())

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
