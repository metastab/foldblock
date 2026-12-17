import { Component, type ErrorInfo, type ReactNode } from "react";

interface ErrorBoundaryState {
  error: Error | null;
}

export class AppErrorBoundary extends Component<
  { children: ReactNode },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error("Foldblock UI error:", error, info.componentStack);
  }

  render(): ReactNode {
    if (this.state.error) {
      return (
        <div
          className="w-screen h-screen flex items-center justify-center p-6"
          style={{
            backgroundColor: "var(--md-sys-color-surface-dim)",
            color: "var(--md-sys-color-on-surface)",
          }}
        >
          <div
            className="max-w-lg w-full rounded-[28px] p-6 space-y-4"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <h2 className="text-lg font-semibold">Unexpected Interface Error</h2>
            <p
              className="text-xs font-mono p-3 rounded-[16px] break-all selectable-text"
              style={{
                backgroundColor: "var(--md-sys-color-error-container)",
                color: "var(--md-sys-color-on-error-container)",
              }}
            >
              {this.state.error.message || String(this.state.error)}
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="h-9 px-5 rounded-full text-xs font-semibold cursor-pointer"
              style={{
                backgroundColor: "var(--md-sys-color-primary)",
                color: "var(--md-sys-color-on-primary)",
              }}
            >
              Reload Interface
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
