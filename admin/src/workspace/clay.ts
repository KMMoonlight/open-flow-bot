import { localizedLabels } from "@/i18n";
export const shapeNames = localizedLabels({
  pebble: "圆石", cloud: "云朵", drop: "水滴", pillow: "软枕", mochi: "团子",
  dome: "圆顶", heart: "爱心", star: "星星", flower: "小花", flame: "火苗",
  cat: "小猫", rabbit: "兔子", bear: "小熊", frog: "青蛙", fox: "狐狸",
  owl: "猫头鹰", penguin: "企鹅", octopus: "章鱼", sprout: "嫩芽", planet: "行星",
});

export type ClayShape = keyof typeof shapeNames;
export const shapeIds = Object.keys(shapeNames) as ClayShape[];
export const tones = ["墨黑", "钴蓝", "薄荷绿", "蜂蜜黄", "珊瑚红", "葡萄紫", "樱花粉", "暖橙", "湖水青", "青柠绿"] as const;

const legacyTones: Partial<Record<ClayShape, number>> = {
  cloud: 1, drop: 2, pillow: 3, mochi: 4, dome: 5,
};

export function clayValue(shape: ClayShape, tone: number) {
  return legacyTones[shape] === tone ? `clay:${shape}` : `clay:${shape}:${tone}`;
}

export function parseClay(value?: string | null) {
  const match = /^clay:([a-z]+)(?::([0-9]))?$/.exec(value ?? "");
  if (!match || !Object.hasOwn(shapeNames, match[1])) return null;
  const shape = match[1] as ClayShape;
  const tone = match[2] === undefined ? legacyTones[shape] : Number(match[2]);
  return tone === undefined ? null : { shape, tone };
}

export const shapePaths: Record<ClayShape, string> = {
  pebble: "M20 3 C31.5 3 37 8.5 37 20 C37 31.5 31.5 37 20 37 C8.5 37 3 31.5 3 20 C3 8.5 8.5 3 20 3 Z",
  cloud:
    "M20 4.8 C25.4 4.8 29 7.5 30.2 11.4 C34.2 12.2 37.2 15.6 37.2 20.1 C37.2 24.4 34.4 27.8 30.6 28.7 C29.5 32.8 25.6 35.8 20 35.8 C14.4 35.8 10.5 32.8 9.4 28.7 C5.6 27.8 2.8 24.4 2.8 20.1 C2.8 15.6 5.8 12.2 9.8 11.4 C11 7.5 14.6 4.8 20 4.8 Z",
  drop: "M20 3.2 C24.6 3.2 35 14.8 35 23.8 C35 31.5 28.6 36.8 20 36.8 C11.4 36.8 5 31.5 5 23.8 C5 14.8 15.4 3.2 20 3.2 Z",
  pillow:
    "M20 5.5 C29.8 5.5 36.8 9.2 36.8 20 C36.8 30.8 29.8 34.5 20 34.5 C10.2 34.5 3.2 30.8 3.2 20 C3.2 9.2 10.2 5.5 20 5.5 Z",
  dome: "M20 3.4 C29.5 3.4 35.8 10.6 35.8 21.6 C35.8 29.8 32.8 36.2 20 36.2 C7.2 36.2 4.2 29.8 4.2 21.6 C4.2 10.6 10.5 3.4 20 3.4 Z",
  mochi:
    "M20 4.2 C26.8 4.2 36.2 16.4 36.2 25.4 C36.2 32.6 30.2 36.2 20 36.2 C9.8 36.2 3.8 32.6 3.8 25.4 C3.8 16.4 13.2 4.2 20 4.2 Z",
  heart: "M20 36 C17 36 2 25 2 14.5 C2 4 14 1 20 10 C26 1 38 4 38 14.5 C38 25 23 36 20 36Z",
  star: "M16 5 Q20 -2 24 5 L28 12 L35 13 Q42 14 37 20 L31.5 26 L32 33 Q32.6 39 26.5 36.5 L20 33.5 L13.5 36.5 Q7.4 39 8 33 L8.5 26 L3 20 Q-2 14 5 13 L12 12Z",
  flower: "M12 9 C12 -1 28 -1 28 9 C37 5 42 18 34 22 C43 28 32 40 25 34 C22 41 11 39 12 32 C3 36 -2 24 6 20 C-2 14 5 5 12 9Z",
  flame: "M21 1 C29 5 31 11 30 16 Q34 14 34 11 C44 27 32 38 20 38 C6 38 0 25 7 14 L10 18 C10 9 20 10 21 1Z",
  cat: "M5 17 L5 7 Q5 1 11 5 L16 9 Q20 8 24 9 L29 5 Q35 1 35 7 L35 17 C42 30 32 37 20 37 C8 37 -2 30 5 17Z",
  rabbit: "M9 17 C-1 -1 13 -6 17 14 L23 14 C27 -6 41 -1 31 17 C42 27 33 38 20 38 C7 38 -2 27 9 17Z",
  bear: "M5 16 C-4 5 11 -2 15 8 Q20 7 25 8 C29 -2 44 5 35 16 C41 29 33 37 20 37 C7 37 -1 29 5 16Z",
  frog: "M4 17 C1 5 14 0 18 10 L22 10 C26 0 39 5 36 17 C44 28 33 36 20 36 C7 36 -4 28 4 17Z",
  fox: "M5 18 Q1 10 3 4 Q5 0 15 10 Q20 8 25 10 Q35 0 37 4 Q39 10 35 18 L39 24 Q38 29 23 37 Q20 39 17 37 Q2 29 1 24Z",
  owl: "M4 6 Q3 1 9 5 L15 9 Q20 8 25 9 L31 5 Q37 1 36 6 L35 15 C40 31 32 38 20 38 C8 38 0 31 5 15Z",
  penguin: "M6 19 C7 -2 33 -2 34 19 Q41 28 37 30 L33 29 C29 40 11 40 7 29 L3 30 Q-1 28 6 19Z",
  octopus: "M4 22 C1 -4 39 -4 36 22 C35 27 41 27 38 32 Q35 36 30 32 Q27 41 20 34 Q13 41 10 32 Q5 36 2 32 C-1 27 5 27 4 22Z",
  sprout: "M18 12 Q6 13 6 3 Q18 1 20 10 Q23 0 34 2 Q34 12 22 12 L22 14 C41 13 42 38 20 38 C-2 38 -1 13 18 14Z",
  planet: "M35 20 A15 15 0 1 1 5 20 A15 15 0 1 1 35 20Z",
};
