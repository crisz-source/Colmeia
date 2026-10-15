import "./styles.css";

// A mesma página serve a janela principal e as janelas destacadas
// (index.html?pane=<id>).
const paneParam = new URLSearchParams(location.search).get("pane");
if (paneParam) {
  void import("./popout").then((m) => m.runPopout(Number(paneParam)));
} else {
  void import("./app").then((m) => m.runMain());
}
