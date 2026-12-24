import { initEditor } from "./editor";
import { initGame } from "./game";
import { initLibrary } from "./library";
import { initMatch } from "./match";
import * as nav from "./nav";
import { initTournament } from "./tournament";

initGame();
initMatch();
initLibrary();
initTournament();
initEditor();
nav.open("play");
