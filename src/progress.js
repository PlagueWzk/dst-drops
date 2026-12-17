(() => {
  if (location.origin !== "https://live.bilibili.com") return null;
  // WebView2 ExecuteScript 不等待 Promise，下一次采样再读取结果。
  const state = window.__dstDropsProgress;
  if (state) {
    if (!state.done) return null;
    delete window.__dstDropsProgress;
    return state.result;
  }
  const request = window.__dstDropsProgress = {done: false};
  fetch("https://api.live.bilibili.com/activity_php/v1/Famine/userWatchTime?_=" + Date.now(), {
    credentials: "include", cache: "no-store", redirect: "error", signal: AbortSignal.timeout(12000)
  }).then(response => response.json()).then(({code, data}) => {
    request.result = {code, bind_status: data?.bind_status, duration: data?.duration};
  }).catch(() => {
    request.result = {};
  }).finally(() => { request.done = true; });
  return null;
})()
