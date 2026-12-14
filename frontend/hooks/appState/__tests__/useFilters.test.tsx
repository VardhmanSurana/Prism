import React from 'react';
import { describe, it, expect } from 'vitest';
import { render, fireEvent, screen } from '@testing-library/react';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { useFilters } from '../useFilters';

const TestHarness: React.FC = () => {
  const { currentView, setCurrentView, activeFilters, setActiveFilters } = useFilters();
  const location = useLocation();

  return (
    <div>
      <div data-testid="view">{currentView}</div>
      <div data-testid="path">{location.pathname + location.search}</div>
      <div data-testid="query">{activeFilters?.query ?? ''}</div>
      <button type="button" onClick={() => setCurrentView('settings')}>
        Go Settings
      </button>
      <button
        type="button"
        onClick={() => {
          setCurrentView('albums');
          setActiveFilters(null);
        }}
      >
        Go Albums And Clear
      </button>
      <button type="button" onClick={() => setActiveFilters({ query: 'sunset' })}>
        Search Sunset
      </button>
      <button type="button" onClick={() => setActiveFilters(null)}>
        Clear Search
      </button>
    </div>
  );
};

describe('useFilters', () => {
  it('switches views without concurrent filter clearing reverting the route', () => {
    render(
      <MemoryRouter initialEntries={['/?q=mountain']}>
        <TestHarness />
      </MemoryRouter>
    );

    expect(screen.getByTestId('view').textContent).toBe('gallery');
    expect(screen.getByTestId('query').textContent).toBe('mountain');

    fireEvent.click(screen.getByText('Go Albums And Clear'));
    expect(screen.getByTestId('view').textContent).toBe('albums');
    expect(screen.getByTestId('path').textContent).toBe('/albums');
    expect(screen.getByTestId('query').textContent).toBe('');

    fireEvent.click(screen.getByText('Go Settings'));
    expect(screen.getByTestId('view').textContent).toBe('settings');
    expect(screen.getByTestId('path').textContent).toBe('/settings');
  });

  it('syncs search query to URL search params', () => {
    render(
      <MemoryRouter initialEntries={['/']}>
        <TestHarness />
      </MemoryRouter>
    );

    fireEvent.click(screen.getByText('Search Sunset'));
    expect(screen.getByTestId('path').textContent).toBe('/?q=sunset');
    expect(screen.getByTestId('query').textContent).toBe('sunset');

    fireEvent.click(screen.getByText('Clear Search'));
    expect(screen.getByTestId('path').textContent).toBe('/');
    expect(screen.getByTestId('query').textContent).toBe('');
  });
});
