import openFlowIcon from "@/assets/openflow.svg?no-inline";
import { PRODUCT_NAME } from "@/brand";

export function OpenFlowMark({ size = 28 }: { size?: number }) {
  return <img src={openFlowIcon} width={size} height={size} alt="" />;
}

export function OpenFlowLogo() {
  return (
    <span className="inline-flex items-center gap-2.5 align-middle text-[20px] font-bold leading-none tracking-[-0.04em] text-ink">
      <OpenFlowMark />
      {PRODUCT_NAME}
    </span>
  );
}
