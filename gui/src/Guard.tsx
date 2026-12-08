import { Component, type ReactNode } from "react";

/** Keeps a form that cannot be drawn from taking down the whole window. */
export default class Guard extends Component<{ children: ReactNode }, { error: string }> {
  state = { error: "" };
  static getDerivedStateFromError(e: unknown) {
    return { error: String(e) };
  }
  render() {
    return this.state.error ? (
      <pre className="error" role="alert">{`This form could not be drawn. Use the JSON tab.\n${this.state.error}`}</pre>
    ) : (
      this.props.children
    );
  }
}
