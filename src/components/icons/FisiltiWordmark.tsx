import FisiltiMark from "./FisiltiMark";

// A constant, not inline JSX text, so the no-literal-string lint rule does
// not flag the product name.
const BRAND_NAME = "Fısıltı";

/** The app tile with the name next to it, for the first-run screens. */
const FisiltiWordmark = ({ className = "" }: { className?: string }) => (
  <div className={`flex items-center gap-3 ${className}`}>
    <span className="grid h-12 w-12 place-items-center rounded-[13px] bg-gradient-to-br from-[#9a6bff] to-[#4a1fc4] text-white">
      <FisiltiMark width={30} height={30} className="!text-white" />
    </span>
    <span className="text-[34px] font-semibold tracking-tight">
      {BRAND_NAME}
    </span>
  </div>
);

export default FisiltiWordmark;
