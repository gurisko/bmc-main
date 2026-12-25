// Copyright (C) 2025  Braiins Systems s.r.o.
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

import { Component } from 'react';
import { useIntl, type IntlShape } from 'react-intl';
import { useNavigate, type NavigateFunction } from 'react-router';

// App, lib
import { URLS } from '@/constants';
import * as pb from '@/proto';
import { setState } from '@/lib/react';
import { store } from '@/store';

// Components
import { InlineNotificationsGroup } from '@/components';
import { Setup } from './components/Setup';
import { type FormState, toFormErrors } from './fn';

// Styles
import '@/styles/carbon/carbon.global.scss';
import css from './Init.scss';

interface Props {
    intl: IntlShape;
    navigate: NavigateFunction;
}

interface State {
    isLoading: boolean;
    isSaving: boolean;

    // Kept apart from the form errors: the form itself is held back until these clear.
    loadError: null | string[];
    data: FormState;
    timezones: Array<pb.Timezone>;
}
const getInitialState = (): State => ({
    isLoading: false,
    isSaving: false,

    loadError: null,
    data: {
        values: {},
        errors: null,
    },
    timezones: [],
});

class View extends Component<Props, State> {
    readonly state = getInitialState();

    componentDidMount = () => this.#loadConfig();
    componentWillUnmount = () => pb.abort.all(this);

    private abortLoadConfig = pb.abort.get();
    #loadConfig = async (): Promise<void> => {
        const { formatMessage, timeZone } = this.props.intl;
        const { signal } = this.abortLoadConfig.replace();

        await setState(this, { isLoading: true, loadError: null });
        let timezones: Array<pb.Timezone> = [];
        let loadError: null | string[] = null;
        const res: FormState = {
            values: {},
            errors: null,
        };

        try {
            const v = await pb.rpc.init.getSettingsData({}, { signal });
            timezones = v.timezones;

            // Try to detect browser timezone from react-intl first, fallback to Intl API, then server default
            const browserTimezone = timeZone ?? Intl.DateTimeFormat().resolvedOptions().timeZone;
            const selectedTimezone =
                timezones.find(x => x.id === browserTimezone) ?? timezones.find(x => x.id === v.timezoneId);

            res.values = {
                timezone: selectedTimezone,
                timeFormat: v.timeFormat || undefined,
                dateFormat: v.dateFormat || undefined,
                numberFormat: v.numberFormat || undefined,
                temperatureUnits: v.temperatureUnit || undefined,
                unitSystem: v.unitSystem || undefined,
            };
        } catch ($) {
            if (pb.abort.is($)) return;
            loadError = pb.collectAllErrors($, formatMessage({ defaultMessage: 'Failed to load initial values!' }));
        }

        this.setState({ isLoading: false, loadError, timezones, data: res });
    };

    #handleChange = <Key extends keyof FormState['values']>(key: Key) => {
        return (value: FormState['values'][Key]): void => {
            this.setState(s => ({
                data: {
                    errors: null,
                    values: {
                        ...s.data.values,
                        [key]: value,
                    },
                },
            }));
        };
    };
    #getFieldError = <Key extends keyof FormState['values']>(key: Key): Maybe<string> => {
        const { errors } = this.state.data;
        return pb.renderFieldErrorsAsList(errors?.fields?.[key]);
    };

    #leaveSetup = (): void => {
        // The page stays loaded, so it reads the preferences the form saved.
        // A device that now wants a password refuses this, and its login reads them instead.
        void store.loadFormats();
        this.props.navigate(URLS.auth.login, { replace: true });
    };

    private abortSubmit = pb.abort.get();
    #submit = async (): Promise<void> => {
        const {
            // Security
            password1,
            password2,

            // Time & format
            timezone,
            dateFormat,
            numberFormat,
            timeFormat,
            temperatureUnits,
            unitSystem,
        } = this.state.data.values;
        const {
            intl: { formatMessage },
        } = this.props;

        if (password1 != null && password1 !== password2) {
            this.setState(s => ({
                data: {
                    ...s.data,
                    errors: {
                        fields: {
                            password2: [formatMessage({ defaultMessage: 'Passwords have to match!' })],
                        },
                    },
                },
            }));
            return;
        }

        const request = pb.create(pb.SettingsRequestSchema, {
            dateFormat,
            numberFormat,
            password: password1,
            timezoneId: timezone?.id,
            timeFormat,
            temperatureUnit: temperatureUnits,
            unitSystem,
        });

        const { signal } = this.abortSubmit.replace();
        this.setState({ isSaving: true });
        try {
            await pb.rpc.init.setupDevice(request, { signal });
            this.#leaveSetup();
        } catch ($) {
            if (pb.abort.is($)) return;
            const errors = toFormErrors(
                $,
                formatMessage({
                    defaultMessage: 'Failed to save the device setup!',
                    description:
                        'Initial setup form error when saving the setup fails, such as with the device unreachable',
                }),
            );
            this.setState(s => ({ isSaving: false, data: { ...s.data, errors } }));
        }
    };

    render() {
        const {
            isLoading,
            isSaving,
            loadError,
            timezones,
            data: { values, errors },
        } = this.state;
        const { formatMessage } = this.props.intl;

        const disabled: boolean = isLoading || isSaving;
        const retry = { label: formatMessage({ defaultMessage: 'Retry' }), onClick: this.#loadConfig };

        return (
            <div className={css.root}>
                <div className={css.innerSetup}>
                    <InlineNotificationsGroup
                        kind="error"
                        theme="inverse"
                        items={loadError?.map(text => ({ children: text, action: retry })) ?? errors?.global}
                        stretch
                    />
                    {loadError !== null ? null : (
                        <Setup
                            timeFormat={{
                                disabled,
                                value: values.timeFormat || null,
                                error: this.#getFieldError('timeFormat'),
                                onChange: this.#handleChange('timeFormat'),
                            }}
                            timezone={{
                                value: values.timezone || null,
                                disabled,
                                items: timezones,
                                error: this.#getFieldError('timezone'),
                                onChange: this.#handleChange('timezone'),
                            }}
                            dateFormat={{
                                disabled,
                                value: values.dateFormat || null,
                                error: this.#getFieldError('dateFormat'),
                                onChange: this.#handleChange('dateFormat'),
                            }}
                            numberFormat={{
                                disabled,
                                value: values.numberFormat || null,
                                error: this.#getFieldError('numberFormat'),
                                onChange: this.#handleChange('numberFormat'),
                            }}
                            temperatureUnits={{
                                disabled,
                                value: values.temperatureUnits || null,
                                error: this.#getFieldError('temperatureUnits'),
                                onChange: this.#handleChange('temperatureUnits'),
                            }}
                            unitSystem={{
                                disabled,
                                value: values.unitSystem || null,
                                error: this.#getFieldError('unitSystem'),
                                onChange: this.#handleChange('unitSystem'),
                            }}
                            // Password
                            password1={{
                                disabled,
                                value: values.password1 || null,
                                error: this.#getFieldError('password1'),
                                onChange: this.#handleChange('password1'),
                            }}
                            password2={{
                                disabled,
                                value: values.password2 || null,
                                error: this.#getFieldError('password2'),
                                onChange: this.#handleChange('password2'),
                            }}
                            // Form
                            onSubmit={this.#submit}
                            submitDisabled={pb.hasFormErrors(errors)}
                            submitting={isSaving}
                        />
                    )}
                </div>
            </div>
        );
    }
}

export default function InitSetup() {
    const intl = useIntl();
    const navigate = useNavigate();
    return <View intl={intl} navigate={navigate} />;
}
