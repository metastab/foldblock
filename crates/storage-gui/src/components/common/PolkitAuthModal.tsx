import { AnimatePresence, motion } from "framer-motion";
import { ShieldCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { PolkitAuthPromptEvent } from "../../api/types";
import { SquircleButton } from "../m3/SquircleButton";

interface PolkitAuthModalProps {
  prompt: PolkitAuthPromptEvent | null;
  onSubmit: (requestId: number, password: string | null) => Promise<void>;
}

export function PolkitAuthModal({ prompt, onSubmit }: PolkitAuthModalProps) {
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    setPassword("");
    setSubmitting(false);
    if (prompt) {
      window.setTimeout(() => {
        inputRef.current?.focus();
      }, 20);
    }
  }, [prompt]);

  const handleCancel = async () => {
    if (!prompt || submitting) return;
    setSubmitting(true);
    setPassword("");
    await onSubmit(prompt.request_id, null);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!prompt || submitting) return;
    const secret = password;
    setSubmitting(true);
    setPassword("");
    await onSubmit(prompt.request_id, secret);
  };

  return (
    <AnimatePresence>
      {prompt && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={() => void handleCancel()}
        >
          <motion.form
            onSubmit={(e) => void handleSubmit(e)}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 8 }}
            transition={{ duration: 0.16 }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-[28px] p-6 space-y-4 shadow-2xl"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <div className="flex items-center gap-3">
              <div
                className="w-10 h-10 rounded-[14px] flex items-center justify-center shrink-0"
                style={{
                  backgroundColor: "var(--md-sys-color-primary-container)",
                  color: "var(--md-sys-color-on-primary-container)",
                }}
              >
                <ShieldCheck size={20} />
              </div>
              <div className="min-w-0">
                <h3 className="text-base font-semibold tracking-tight truncate">
                  {prompt.title}
                </h3>
                <p
                  className="text-xs"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Polkit authentication fallback
                </p>
              </div>
            </div>

            <p
              className="text-xs leading-relaxed whitespace-pre-line rounded-[18px] p-3"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container)",
                color: "var(--md-sys-color-on-surface-variant)",
              }}
            >
              {prompt.message}
            </p>

            <input
              ref={inputRef}
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.stopPropagation();
                  void handleCancel();
                }
              }}
              placeholder={prompt.prompt || "Password"}
              className="w-full h-11 px-4 rounded-full text-sm focus:outline-none"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                color: "var(--md-sys-color-on-surface)",
                boxShadow: "inset 0 0 0 1px var(--md-sys-color-outline-variant)",
              }}
            />

            <div className="flex items-center justify-end gap-2.5 pt-1">
              <SquircleButton
                variant="text"
                size="sm"
                onClick={() => void handleCancel()}
                disabled={submitting}
              >
                Cancel
              </SquircleButton>
              <SquircleButton
                type="submit"
                variant="filled"
                size="sm"
                disabled={submitting || password.length === 0}
              >
                {submitting ? "Verifying..." : "Authenticate"}
              </SquircleButton>
            </div>
          </motion.form>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
