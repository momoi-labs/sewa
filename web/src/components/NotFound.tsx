import { Button, EmptyState, EmptyStateActions, EmptyStateDescription } from '@momoi-labs/kiso-react';
import { Link } from '@tanstack/react-router';

import './ErrorPage.css';
import lost from './error-art/error-404.svg?inline';
import lostDark from './error-art/error-404-dark.svg?inline';

export function NotFound() {
  return (
    <EmptyState variant="informational" className="error-page">
      <img className="error-page-art" data-art="lost" src={lost} alt="" />
      <img className="error-page-art error-page-art-dark" src={lostDark} alt="" />
      <p className="mono">Error 404</p>
      <h1 className="error-page-title">This page does not exist</h1>
      <EmptyStateDescription>The address names no page of sewa.</EmptyStateDescription>
      <EmptyStateActions>
        <Button asChild>
          <Link to="/">Go to the hosts</Link>
        </Button>
      </EmptyStateActions>
    </EmptyState>
  );
}
