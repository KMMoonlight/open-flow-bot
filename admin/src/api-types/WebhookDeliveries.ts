import type { WebhookDeliveryResponse } from "./WebhookDeliveryResponse";

export type WebhookDeliveries = { deliveries: Array<WebhookDeliveryResponse>, limit: number, offset: number, };
