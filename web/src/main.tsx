import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { getSessions } from "./sessions/sessions";
import { bootResume } from "./app/resumeBoot";
import { listenSessionEnd } from "./app/sessionEnd";
import { resolveTheme } from "./app/theme";
import { getStore, readTheme } from "./state/store";
import { learnThisHost } from "./terminal/host";

document.documentElement.dataset.theme = resolveTheme(readTheme());

// A reload keeps the shell (and any agent the last page started) alive: stop those before any UI exists.
void getSessions().reset();
// This computer's name, once, before any terminal starts: OSC 7 from it counts as local in every terminal.
void learnThisHost();
// Quitting or a Windows logoff: save once while the terminals still run, then no automatic save (app/sessionEnd.ts)
listenSessionEnd();
void getStore().actions.init();
// Restore sessions that continue after an update restart or crash.
bootResume();
createRoot(document.getElementById("root")!).render(<App />);
