const input = document.querySelector("input");
chrome.storage.local.get("port").then(data => { input.value = data.port ?? 47821; });
document.querySelector("form").onsubmit = async event => {
  event.preventDefault();
  await chrome.storage.local.set({port: input.valueAsNumber});
  document.querySelector("output").textContent = "Saved";
};
