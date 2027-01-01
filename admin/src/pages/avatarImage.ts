import { tr } from "@/i18n";
const side = 128;

export async function readAvatar(file: File) {
  if (file.size > 10 * 1024 * 1024) throw new Error(tr("请选择 10 MB 以内的图片"));
  const bytes = new Uint8Array(await file.slice(0, 12).arrayBuffer());
  const magic = String.fromCharCode(...bytes);
  const jpeg = magic.startsWith("\xff\xd8\xff");
  const png = magic.startsWith("\x89PNG\r\n\x1a\n");
  const webp = magic.startsWith("RIFF") && magic.slice(8) === "WEBP";
  if (!jpeg && !png && !webp) throw new Error(tr("请选择 JPG、PNG 或 WebP 图片"));
  const image = new Image();
  const url = URL.createObjectURL(file);
  try {
    image.src = url;
    await image.decode();
  } catch {
    throw new Error(tr("图片读取失败，请重新选择"));
  } finally {
    URL.revokeObjectURL(url);
  }
  if (!image.naturalWidth || !image.naturalHeight || image.naturalWidth * image.naturalHeight > 40_000_000) {
    throw new Error(tr("图片尺寸过大，请选择 4000 万像素以内的图片"));
  }
  return image;
}

export function cropAvatar(image: HTMLImageElement, position: number) {
  const width = image.naturalWidth;
  const height = image.naturalHeight;
  const size = Math.min(width, height);
  const x = (width - size) * position / 100;
  const y = (height - size) * position / 100;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = side;
  const context = canvas.getContext("2d");
  if (!context) throw new Error(tr("图片处理失败，请重新选择"));
  context.imageSmoothingQuality = "high";
  context.drawImage(image, x, y, size, size, 0, 0, side, side);
  return canvas.toDataURL("image/png");
}
