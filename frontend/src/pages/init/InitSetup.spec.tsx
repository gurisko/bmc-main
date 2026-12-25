// Copyright (C) 2026  Braiins Forge s.r.o.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// Braiins Systems s.r.o. and Braiins Forge s.r.o. each reserve the right
// to grant any party a license to this program, or any part thereof,
// under any terms, and such a grant shall be considered distinct from
// the grant above.

import { afterEach, describe, test, expect, rstest } from '@rstest/core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react/pure';
import { MemoryRouter, Route, Routes } from 'react-router';
import { IntlProvider } from 'react-intl';
import { HelmetProvider } from '@dr.pogodin/react-helmet';
import { Code, ConnectError } from '@connectrpc/connect';

import InitSetup from './InitSetup';
import * as pb from '@/proto';
import { mocks } from '@/proto/transport';
import { store } from '@/store';
import { URLS } from '@/constants';
import type { ServiceMocks } from '@/lib/proto';
import { timezones } from '@/mocks';
import { deckSystemWire } from '@/pages/workspace/Display/capabilities.fixture';

// `mocks.service` wants every method typed;
// at runtime it only registers what we pass.
// This lets us register a typed subset.
type AnyService = Parameters<typeof mocks.service>[0];
function registerMocks<S extends AnyService>(service: S, methods: Partial<ServiceMocks<S>>): void {
    mocks.service(service, methods as ServiceMocks<S>);
}

const settingsData = pb.create(pb.SettingsDataResponseSchema, {
    timezones,
    timezoneId: timezones[0]?.id ?? 'Europe/Prague',
    timeFormat: pb.TimeFormat.TIME_FORMAT_24_HOUR,
    dateFormat: pb.DateFormat.DD_MM_YYYY_DOT,
    numberFormat: pb.NumberFormat.SPACE_GROUP_COMMA_DECIMAL,
    temperatureUnit: pb.TemperatureUnit.CELSIUS,
    unitSystem: pb.UnitSystem.METRIC,
});

type SetupDeviceMock = ServiceMocks<typeof pb.services.InitialSetupService>['setupDevice'];

function installMocks(setupDevice: SetupDeviceMock): void {
    mocks.clear();
    registerMocks(pb.services.InitialSetupService, {
        getSettingsData: () => settingsData,
        setupDevice,
    });
}

/**
 * Boots the store as a device whose languages
 * are on, or as one without them.
 */
function bootOffering(i18n: boolean): void {
    Object.assign(window, { SYSTEM: { ...deckSystemWire(), i18n } });
    store.boot();
    Reflect.deleteProperty(window, 'SYSTEM');
}

function renderPage() {
    return render(
        <HelmetProvider>
            <IntlProvider locale="en">
                <MemoryRouter>
                    <InitSetup />
                </MemoryRouter>
            </IntlProvider>
        </HelmetProvider>,
    );
}

afterEach(() => {
    cleanup();
    bootOffering(false);
    mocks.clear();
    rstest.restoreAllMocks();
});

describe('InitSetup', () => {
    test('a display device leaving the setup has the store read what the form saved', async () => {
        installMocks(rstest.fn(() => ({})));
        const load = rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        renderPage();

        await screen.findByText('Time, Date and Regional Settings');
        fireEvent.click(screen.getByRole('button', { name: 'Save and Continue' }));

        await waitFor(() => expect(load).toHaveBeenCalledTimes(1));
    });

    test('a display device leaving the setup lands on the login page', async () => {
        installMocks(rstest.fn(() => ({})));
        rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        render(
            <HelmetProvider>
                <IntlProvider locale="en">
                    <MemoryRouter initialEntries={[URLS.pages.initSetup]}>
                        <Routes>
                            <Route path={URLS.pages.initSetup} element={<InitSetup />} />
                            <Route path={URLS.auth.login} element={<p>Login page</p>} />
                        </Routes>
                    </MemoryRouter>
                </IntlProvider>
            </HelmetProvider>,
        );

        await screen.findByText('Time, Date and Regional Settings');
        fireEvent.click(screen.getByRole('button', { name: 'Save and Continue' }));

        expect(await screen.findByText('Login page')).toBeTruthy();
    });

    test('a setup can have dates follow the language', async () => {
        let received: pb.SettingsRequest | undefined;
        installMocks(({ req }) => {
            received = req;
            return {};
        });
        rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        bootOffering(true);
        renderPage();

        fireEvent.click(await screen.findByText('DD.MM.YYYY'));
        fireEvent.click(await screen.findByText('Follow the language'));
        fireEvent.click(screen.getByRole('button', { name: 'Save and Continue' }));

        await waitFor(() => expect(received).toBeDefined());
        expect(received?.dateFormat).toBe(pb.DateFormat.FOLLOW_LANGUAGE);
    });

    test('a setup can have numbers follow the language', async () => {
        let received: pb.SettingsRequest | undefined;
        installMocks(({ req }) => {
            received = req;
            return {};
        });
        rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        bootOffering(true);
        renderPage();

        fireEvent.click(await screen.findByText('1 234 567,89'));
        fireEvent.click(await screen.findByText('Follow the language'));
        fireEvent.click(screen.getByRole('button', { name: 'Save and Continue' }));

        await waitFor(() => expect(received).toBeDefined());
        expect(received?.numberFormat).toBe(pb.NumberFormat.FOLLOW_LANGUAGE);
    });

    test('a setup without the languages offers no layout that follows them', async () => {
        installMocks(() => ({}));
        rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        renderPage();

        fireEvent.click(await screen.findByText('DD.MM.YYYY'));

        expect(await screen.findByText('M/D/YYYY')).toBeDefined();
        expect(screen.queryByText('Follow the language')).toBeNull();
    });

    test('a setup without the languages offers no number format that follows them', async () => {
        installMocks(() => ({}));
        rstest.spyOn(store, 'loadFormats').mockResolvedValue();
        renderPage();

        fireEvent.click(await screen.findByText('1 234 567,89'));

        expect(await screen.findByText('1,234,567.89')).toBeDefined();
        expect(screen.queryByText('Follow the language')).toBeNull();
    });

    test('a failed settings load holds the form behind a Retry that reloads it', async () => {
        let attempts = 0;
        installMocks(rstest.fn(() => ({})));
        registerMocks(pb.services.InitialSetupService, {
            getSettingsData: () => {
                attempts += 1;
                if (attempts === 1) throw new ConnectError('boom', Code.Unavailable);
                return settingsData;
            },
            setupDevice: rstest.fn(() => ({})),
        });
        renderPage();

        const retry = await screen.findByRole('button', { name: 'Retry' });
        expect(screen.queryByText('Time, Date and Regional Settings')).toBeNull();

        fireEvent.click(retry);

        await screen.findByText('Time, Date and Regional Settings');
        expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
    });
});
