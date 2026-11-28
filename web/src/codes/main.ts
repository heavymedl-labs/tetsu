// The script of the recovery codes page: it registers the codes island (./island.ts) with the browser's own registry
// and window.

import { browserPage, define } from "./island";

define(customElements, browserPage(window));
