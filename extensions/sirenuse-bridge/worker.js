let socket, retryAt = 0, port;
const validPort = value => Number.isInteger(value) && value >= 1024 && value <= 65535;
chrome.storage.local.get("port").then(saved => {
  port = validPort(saved.port) ? saved.port : 47821;
});
chrome.storage.onChanged.addListener((changes, area) => {
  if (area !== "local" || !changes.port) return;
  port = validPort(changes.port.newValue) ? changes.port.newValue : 47821;
  socket?.close();
  socket = undefined;
  retryAt = 0;
});
chrome.runtime.onMessage.addListener((tick, sender) => {
  if (!port || sender.id !== chrome.runtime.id ||
      !["https://music.youtube.com", "https://open.spotify.com"].includes(sender.origin)) return;
  if (socket?.readyState === WebSocket.OPEN) {
    if (!socket.bufferedAmount) socket.send(JSON.stringify(tick));
  } else if ((!socket || socket.readyState === WebSocket.CLOSED) && Date.now() >= retryAt) {
    retryAt = Date.now() + 5000;
    socket = new WebSocket("ws://127.0.0.1:" + port + "/timing");
    const current = socket;
    current.onopen = () => { if (socket === current) current.send(JSON.stringify(tick)); };
  }
});
