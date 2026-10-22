import { Component, ErrorInfo, ReactNode } from 'react';
import { API_BASE } from '../../constants';
import { NotFound } from './NotFound';

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
  error: Error | null;
}

/**
 * CHUNK_LOAD_ERROR - Matches the error messages browsers/bundlers produce when
 * a lazily imported module (or its chunk) fails to load, which is effectively
 * a 404 for a code-split asset.
 */
const CHUNK_LOAD_ERROR =
  /Failed to fetch dynamically imported module|error loading dynamically imported module|Importing a module script failed|Loading chunk \d+ failed/i;

/**
 * isChunkLoadError - Returns true when the error came from a failed module fetch.
 */
function isChunkLoadError(error: Error | null): boolean {
  return !!error && CHUNK_LOAD_ERROR.test(error.message);
}

export class ErrorBoundary extends Component<Props, State> {
  public state: State = {
    hasError: false,
    error: null,
  };

  public static getDerivedStateFromError(error: Error): State {
    return { hasError: true, error };
  }

  public componentDidCatch(error: Error, errorInfo: ErrorInfo) {
    console.error('ErrorBoundary caught an error:', error, errorInfo);
    try {
      fetch(`${API_BASE}/api/v1/telemetry/log`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          event_type: 'error',
          component: 'ErrorBoundary',
          action: 'react_component_crash',
          metadata_json: JSON.stringify({
            message: error.message,
            stack: error.stack,
            componentStack: errorInfo.componentStack,
          }),
          status: 'error',
        }),
      }).catch(() => {});
    } catch {
      // Ignore telemetry failures in error boundary
    }
  }

  private handleRetry = () => {
    this.setState({ hasError: false, error: null });
  };

  private handleBackHome = () => {
    // A failed dynamic import leaves the module cached as failed, so a full
    // page load (rather than client-side navigation) is required to recover.
    window.location.assign('/');
  };

  public render() {
    if (this.state.hasError) {
      if (isChunkLoadError(this.state.error)) {
        return (
          <div className="flex min-h-screen w-full flex-col items-center justify-center bg-background text-gray-100">
            <NotFound hardNavigation onBackHome={this.handleBackHome} />
          </div>
        );
      }

      return (
        <div className="flex min-h-screen flex-col items-center justify-center bg-background p-6 text-gray-100">
          <div className="max-w-md w-full rounded-2xl bg-surface border border-border p-8 text-center shadow-xl">
            <h2 className="text-2xl font-bold text-white mb-4">Something went wrong</h2>
            <p className="text-sm text-gray-400 mb-6 font-medium">
              {this.state.error?.message || 'An unexpected error occurred.'}
            </p>
            <button
              onClick={this.handleRetry}
              className="px-6 py-2.5 bg-primary text-black hover:brightness-110 font-bold rounded-xl text-xs uppercase tracking-widest shadow-[0_0_20px_rgba(var(--color-primary),0.15)] transition-transform 150ms cubic-bezier(0.23, 1, 0.32, 1), filter 150ms ease active:scale-95"
            >
              Retry
            </button>
          </div>
        </div>
      );
    }

    return this.props.children;
  }
}
