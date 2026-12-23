import { initEditor } from "./editor";
import { initLibrary } from "./library";
import { initMatch } from "./match";
import * as nav from "./nav";
import { initTournament } from "./tournament";

initMatch();
initLibrary();
initTournament();
initEditor();
nav.open("play");
