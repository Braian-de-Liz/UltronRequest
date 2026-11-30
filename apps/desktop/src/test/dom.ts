// Primeiro preload: o DOM do jsdom precisa existir antes de qualquer import
// do Testing Library (ele confere `document` ao carregar).
import 'global-jsdom/register';
