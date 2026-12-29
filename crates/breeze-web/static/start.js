import init from "./breeze-web.js";
init().catch((e) => { document.getElementById("main").textContent = "Breeze could not start: " + e; });
