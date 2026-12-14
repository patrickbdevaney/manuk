// An external module in a framed document whose relative import has its own relative import.
import { word } from "./lib/dep.js";
document.body.setAttribute("data-r", "module-" + word);
