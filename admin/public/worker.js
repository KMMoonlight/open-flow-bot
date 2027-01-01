self.addEventListener("install", event => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", event => event.waitUntil(self.clients.claim()));
self.addEventListener("push", event => {
  event.waitUntil(self.registration.showNotification("OpenFlow", {
    body: "有新的任务动态", timestamp: Date.now(), tag: "wency-activity", icon: "/icon-192.png",
  }));
});
self.addEventListener("notificationclick", event => {
  event.notification.close();
  event.waitUntil((async () => {
    const destination="/notifications/open/"+Math.floor(event.notification.timestamp/1000);
    return self.clients.openWindow(destination);
  })());
});
