import { Component, type ErrorInfo, type ReactNode } from 'react';
import { activeFirebaseProject } from '../firebase';

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
  message: string;
  isQuota: boolean;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { hasError: false, message: '', isQuota: false };

  static getDerivedStateFromError(error: Error): State {
    const raw = error.message || 'Unexpected rendering error.';
    let readable = raw;
    try {
      const parsed = JSON.parse(raw) as {
        error?: string;
        operationType?: string;
        path?: string | null;
      };
      if (parsed.error && parsed.operationType) {
        readable = `${parsed.operationType.toUpperCase()} failed on ${parsed.path ?? 'database'}: ${parsed.error}`;
      }
    } catch {
      // ignore non-JSON errors
    }
    return {
      hasError: true,
      message: readable,
      isQuota: readable.toLowerCase().includes('quota exceeded'),
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error('Admin UI boundary caught error:', error, info);
  }

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }
    const upgradeUrl = `https://console.firebase.google.com/project/${activeFirebaseProject.projectId}/firestore/databases/${activeFirebaseProject.databaseId}/data?openUpgradeDialog=true`;
    return (
      <div className="min-h-screen bg-[#0b0d14] text-slate-100 flex items-center justify-center p-6">
        <div className="w-full max-w-lg border border-slate-800 bg-[#111420] rounded-xl p-6 space-y-4">
          <h1 className="text-lg font-semibold tracking-tight text-slate-100">
            Console view interrupted
          </h1>
          <p className="text-sm text-slate-400 font-mono break-words leading-relaxed">
            {this.state.message}
          </p>
          {this.state.isQuota && (
            <p className="text-xs text-amber-300 leading-relaxed">
              Firestore free-tier daily quota was reached. It resets automatically at midnight
              Pacific time, or you can inspect usage in{' '}
              <a
                href={upgradeUrl}
                target="_blank"
                rel="noreferrer"
                className="underline hover:text-amber-200"
              >
                Firebase Console
              </a>
              .
            </p>
          )}
          <div className="pt-2 flex items-center gap-3">
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="px-4 py-2 text-sm font-medium rounded-lg bg-violet-600 text-white hover:bg-violet-500 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
            >
              Reload console
            </button>
            <button
              type="button"
              onClick={() => this.setState({ hasError: false, message: '', isQuota: false })}
              className="px-4 py-2 text-sm font-medium rounded-lg border border-slate-700 text-slate-200 hover:bg-slate-800/70 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
            >
              Dismiss
            </button>
          </div>
        </div>
      </div>
    );
  }
}
