self.addEventListener("install", event => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", event => event.waitUntil(self.clients.claim()));
self.addEventListener("push", event => {
  event.waitUntil((async () => {
    const message = await caches.match("/notification-text", { cacheName: "openflow-ui" })
      .then(response => response?.text()).catch(() => null);
    await self.registration.showNotification("OpenFlow", {
      body: message || "有新的任务动态", timestamp: Date.now(), tag: "wency-activity", icon: "/icon-192.png",
    });
  })());
});
self.addEventListener("notificationclick", event => {
  event.notification.close();
  event.waitUntil((async () => {
    const destination="/notifications/open/"+Math.floor(event.notification.timestamp/1000);
    return self.clients.openWindow(destination);
  })());
});
