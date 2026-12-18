use crate::app::{App, Message};
use crate::core::winapi::format_bytes;
use crate::i18n::{Lang, tr};
use crate::ui::components::{h_divider, page_header, primary_button, secondary_button};
use crate::ui::icons;
use crate::ui::motion::{self, StorageSegment};
use crate::ui::theme::{self, FONT_MEDIUM, FONT_REGULAR, FONT_SEMIBOLD, Palette};
use iced::alignment::Vertical;
use iced::widget::{Space, button, column, container, row, scrollable, text, toggler};
use iced::{Element, Length, Padding};

struct Tx {
    title: &'static str,
    sub: &'static str,
    intro: &'static str,
    cpu: &'static str,
    gpu: &'static str,
    ram: &'static str,
    power: &'static str,
    hags: &'static str,
    ram_title: &'static str,
    ram_desc: &'static str,
    ram_action: &'static str,
    ram_running: &'static str,
    ram_used: &'static str,
    ram_available: &'static str,
    ram_last: &'static str,
    ram_standby: &'static str,
    kernel_trim: &'static str,
    file_cache: &'static str,
    admin_hint: &'static str,
    perf_title: &'static str,
    perf_desc: &'static str,
    perf_apply: &'static str,
    perf_applying: &'static str,
    perf_restore: &'static str,
    perf_applied: &'static str,
    hags_title: &'static str,
    hags_desc: &'static str,
    oc_title: &'static str,
    oc_desc: &'static str,
    yes: &'static str,
    no: &'static str,
    admin_required: &'static str,
    tuned: &'static str,
    game_title: &'static str,
    game_desc: &'static str,
    game_scan: &'static str,
    game_boost: &'static str,
    game_boosting: &'static str,
    game_restore: &'static str,
    game_empty: &'static str,
    game_applied: &'static str,
}

static EN: Tx = Tx {
    title: "Hardware & Performance",
    sub: "Inspect the machine, free memory and remove Windows limits",
    intro: "Shows CPU, GPU and memory from Windows, then trims working sets, purges cached pages and unlocks the rated boost. No clock, voltage or multiplier changes.",
    cpu: "Processor",
    gpu: "Graphics",
    ram: "Memory",
    power: "Power plan",
    hags: "GPU scheduling",
    ram_title: "Deep RAM cleanup",
    ram_desc: "Trims working sets and cached pages. As Administrator it also trims all sessions, flushes modified pages, purges standby and drops the file cache.",
    ram_action: "Free RAM now",
    ram_running: "Cleaning RAM...",
    ram_used: "in use",
    ram_available: "available",
    ram_last: "Last cleanup",
    ram_standby: "standby purged",
    kernel_trim: "kernel-wide trim",
    file_cache: "file cache dropped",
    admin_hint: "Without Administrator only your processes are trimmed. Elevate to clean all sessions.",
    perf_title: "Maximum performance mode",
    perf_desc: "Ultimate plan at 100% CPU, no core parking, aggressive boost, kernel resident, larger file cache, throttling off. One click to restore.",
    perf_apply: "Apply performance mode",
    perf_applying: "Applying...",
    perf_restore: "Restore Balanced",
    perf_applied: "settings active",
    hags_title: "Hardware-Accelerated GPU Scheduling",
    hags_desc: "Lets the GPU driver own its command queue (HwSchMode = 2). Usually reduces latency in games. Needs a reboot to take effect.",
    oc_title: "Why there is no overclock slider",
    oc_desc: "Clocks above factory need UEFI/XTU or vendor drivers. This page only removes Windows throttling so parts reach rated boost.",
    yes: "Enabled",
    no: "Disabled",
    admin_required: "Administrator required",
    tuned: "Tuned",
    game_title: "Game boost",
    game_desc: "Applies high priority, discrete GPU, fullscreen optimization off, Game Mode on, DVR off and the performance plan. Restart the game after the first boost.",
    game_scan: "Rescan",
    game_boost: "Boost game",
    game_boosting: "Boosting...",
    game_restore: "Revert boost",
    game_empty: "No visible apps. Start the game, then rescan.",
    game_applied: "actions applied",
};

static PT: Tx = Tx {
    title: "Hardware e Desempenho",
    sub: "Inspecione a máquina, libere memória e remova limites do Windows",
    intro: "Mostra CPU, GPU e memória do Windows, reduz working sets, limpa páginas em cache e libera o boost nominal. Sem alterar clock, voltagem ou multiplicador.",
    cpu: "Processador",
    gpu: "Placa de vídeo",
    ram: "Memória",
    power: "Plano de energia",
    hags: "Agendamento da GPU",
    ram_title: "Limpeza profunda de RAM",
    ram_desc: "Reduz working sets e páginas em cache. Como Administrador, faz trim de todas as sessões, descarrega páginas modificadas, limpa a standby list e derruba o cache de arquivos.",
    ram_action: "Liberar RAM agora",
    ram_running: "Limpando RAM...",
    ram_used: "em uso",
    ram_available: "disponível",
    ram_last: "Última limpeza",
    ram_standby: "standby limpa",
    kernel_trim: "trim global do kernel",
    file_cache: "cache de arquivos liberado",
    admin_hint: "Sem Administrador, só seus processos são reduzidos. Eleve para limpar todas as sessões.",
    perf_title: "Modo desempenho máximo",
    perf_desc: "Plano Ultimate em 100% de CPU, sem core parking, boost agressivo, kernel residente, cache maior, throttling desligado. Um clique para restaurar.",
    perf_apply: "Aplicar modo desempenho",
    perf_applying: "Aplicando...",
    perf_restore: "Restaurar Equilibrado",
    perf_applied: "ajustes ativos",
    hags_title: "Agendamento de GPU acelerado por hardware",
    hags_desc: "Deixa o driver da GPU gerenciar a própria fila de comandos (HwSchMode = 2). Costuma reduzir latência em jogos. Precisa reiniciar para valer.",
    oc_title: "Por que não existe um slider de overclock",
    oc_desc: "Clock acima de fábrica exige UEFI/XTU ou driver do fabricante. Esta tela só remove o throttling do Windows para as peças atingirem o boost nominal.",
    yes: "Ativado",
    no: "Desativado",
    admin_required: "Requer administrador",
    tuned: "Ajustado",
    game_title: "Boost de jogo",
    game_desc: "Aplica prioridade alta, GPU dedicada, tela cheia otimizada desligada, Modo de Jogo ligado, DVR desligado e o plano de desempenho. Reinicie o jogo após o primeiro boost.",
    game_scan: "Reescanear",
    game_boost: "Aplicar boost",
    game_boosting: "Aplicando...",
    game_restore: "Reverter boost",
    game_empty: "Nenhum app visível. Abra o jogo e reescaneie.",
    game_applied: "ações aplicadas",
};

fn tx(lang: Lang) -> &'static Tx {
    match lang {
        Lang::En => &EN,
        Lang::PtBr => &PT,
    }
}

fn section_label<'a>(p: Palette, title: &'a str) -> Element<'a, Message> {
    container(
        text(title)
            .font(FONT_SEMIBOLD)
            .size(12)
            .color(p.text_secondary),
    )
    .padding([0, 4])
    .into()
}

fn spec_cell<'a>(p: Palette, label: &'a str, value: String) -> Element<'a, Message> {
    column![
        text(label).font(FONT_REGULAR).size(11).color(p.text_muted),
        text(value)
            .font(FONT_SEMIBOLD)
            .size(13)
            .color(p.text_primary),
    ]
    .spacing(3)
    .width(Length::Fill)
    .into()
}

fn info_card<'a>(
    p: Palette,
    title: &'a str,
    desc: &'a str,
    control: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            text(title)
                .font(FONT_SEMIBOLD)
                .size(13.5)
                .color(p.text_primary),
            text(desc)
                .font(FONT_REGULAR)
                .size(12)
                .color(p.text_secondary),
            control,
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding([15, 17])
    .style(theme::surface_panel_style(p))
    .into()
}

pub fn view<'a>(app: &'a App, p: Palette) -> Element<'a, Message> {
    let t = tx(app.config.lang);
    let s = tr(app.config.lang);

    let header = page_header(
        p,
        t.title,
        t.sub,
        secondary_button(p, s.refresh.into(), None, Some(Message::RefreshHardware)),
    );

    let cpu_value = if app.hw.cpu_base_mhz > 0 {
        format!("{} · {:.2} GHz", app.hw.cpu_name, app.hw.cpu_ghz())
    } else {
        app.hw.cpu_name.clone()
    };

    let specs_strip = container(
        column![
            row![
                spec_cell(p, t.cpu, cpu_value),
                spec_cell(p, t.gpu, app.hw.gpu_name.clone()),
            ]
            .spacing(18),
            row![
                spec_cell(
                    p,
                    t.ram,
                    format!(
                        "{} / {}",
                        format_bytes(app.hw.ram_used_bytes()),
                        format_bytes(app.hw.ram_total_bytes)
                    )
                ),
                spec_cell(p, t.power, app.hw.power_plan_name.clone()),
            ]
            .spacing(18),
        ]
        .spacing(14),
    )
    .width(Length::Fill)
    .padding([16, 18])
    .style(theme::surface_panel_style(p));

    let intro = container(
        text(t.intro)
            .font(FONT_REGULAR)
            .size(12.5)
            .color(p.text_secondary),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: 4.0,
        bottom: 0.0,
        left: 4.0,
    });

    // ---- RAM card -------------------------------------------------------
    let ram_segments = vec![
        StorageSegment {
            bytes: app.hw.ram_used_bytes(),
            color: p.accent,
        },
        StorageSegment {
            bytes: app.hw.ram_available_bytes,
            color: p.hairline,
        },
    ];
    let ram_bar =
        motion::storage_breakdown_bar(ram_segments, app.hw.ram_total_bytes.max(1), p.hairline);
    let ram_percent = (app.hw.ram_usage_ratio() * 100.0).round() as u32;

    let ram_button = primary_button(
        p,
        if app.ram_cleaning {
            t.ram_running.into()
        } else {
            t.ram_action.into()
        },
        if app.ram_cleaning {
            Some(motion::spinner(
                app.motion.spinner_phase,
                13.0,
                p.text_muted,
                p.hairline,
            ))
        } else {
            None
        },
        if app.ram_cleaning {
            None
        } else {
            Some(Message::OptimizeRam)
        },
    );

    let mut ram_column = column![
        row![
            text(format!("{}% · {}", ram_percent, t.ram_used))
                .font(FONT_MEDIUM)
                .size(12.5)
                .color(p.text_primary),
            Space::new().width(Length::Fill),
            text(format!(
                "{} {} · {} {}",
                format_bytes(app.hw.ram_available_bytes),
                t.ram_available,
                format_bytes(app.hw.ram_total_bytes),
                t.ram,
            ))
            .font(FONT_REGULAR)
            .size(11.5)
            .color(p.text_muted),
        ]
        .align_y(Vertical::Center),
        ram_bar,
        ram_button,
    ]
    .spacing(10);

    if let Some(res) = &app.last_ram_clean {
        let mut meta = format!(
            "{}: {} · {} processes · {} ms · {} {}",
            t.ram_last,
            format_bytes(res.freed_bytes),
            res.processes_trimmed,
            res.elapsed_ms,
            format_bytes(res.available_bytes),
            t.ram_available,
        );
        if res.kernel_trimmed {
            meta.push_str(" · ");
            meta.push_str(t.kernel_trim);
        }
        if res.standby_purged {
            meta.push_str(" · ");
            meta.push_str(t.ram_standby);
        }
        if res.file_cache_flushed {
            meta.push_str(" · ");
            meta.push_str(t.file_cache);
        }
        ram_column = ram_column.push(
            row![
                icons::check(12.5, p.success),
                text(meta).font(FONT_REGULAR).size(11.5).color(p.success),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        );
    }

    let mut ram_card_col = column![
        row![
            text(t.ram_title)
                .font(FONT_SEMIBOLD)
                .size(13.5)
                .color(p.text_primary),
            Space::new().width(Length::Fill),
            if app.last_ram_clean.is_some() {
                text(t.tuned).font(FONT_MEDIUM).size(10.5).color(p.success)
            } else {
                text("")
            },
        ]
        .spacing(8)
        .align_y(Vertical::Center),
        text(t.ram_desc)
            .font(FONT_REGULAR)
            .size(12)
            .color(p.text_secondary),
        ram_column,
    ]
    .spacing(10);

    if !app.hw.is_admin {
        ram_card_col = ram_card_col.push(
            row![
                icons::lock(12.5, p.warning),
                text(t.admin_hint)
                    .font(FONT_REGULAR)
                    .size(11.5)
                    .color(p.warning),
                Space::new().width(Length::Fill),
                secondary_button(
                    p,
                    s.elevate_admin.into(),
                    None,
                    Some(Message::ElevateAsAdmin),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        );
    }

    let ram_card = container(ram_card_col)
        .width(Length::Fill)
        .padding([15, 17])
        .style(theme::surface_panel_style(p));

    // ---- Performance card ----------------------------------------------
    let apply_button = primary_button(
        p,
        if app.perf_applying {
            t.perf_applying.into()
        } else {
            t.perf_apply.into()
        },
        if app.perf_applying {
            Some(motion::spinner(
                app.motion.spinner_phase,
                13.0,
                p.text_muted,
                p.hairline,
            ))
        } else {
            None
        },
        if app.perf_applying {
            None
        } else {
            Some(Message::ApplyMaxPerformance)
        },
    );
    let restore_button = secondary_button(
        p,
        t.perf_restore.into(),
        None,
        Some(Message::RestorePowerDefaults),
    );

    let mut perf_col = column![
        text(t.perf_title)
            .font(FONT_SEMIBOLD)
            .size(13.5)
            .color(p.text_primary),
        text(t.perf_desc)
            .font(FONT_REGULAR)
            .size(12)
            .color(p.text_secondary),
        row![apply_button, restore_button].spacing(8),
    ]
    .spacing(10);

    if !app.perf_actions.is_empty() {
        perf_col = perf_col.push(
            row![
                icons::check(12.5, p.success),
                text(format!("{} {}", app.perf_actions.len(), t.perf_applied))
                    .font(FONT_REGULAR)
                    .size(11.5)
                    .color(p.success),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        );
    }

    let perf_card = container(perf_col)
        .width(Length::Fill)
        .padding([15, 17])
        .style(theme::surface_panel_style(p));

    // ---- HAGS card -------------------------------------------------------
    let hags_control: Element<'a, Message> = if app.hw.is_admin {
        toggler(app.hw.gpu_scheduling)
            .size(20)
            .style(theme::toggler_style(p))
            .on_toggle(Message::ToggleGpuScheduling)
            .into()
    } else {
        text(format!(
            "{} · {}",
            if app.hw.gpu_scheduling { t.yes } else { t.no },
            t.admin_required
        ))
        .font(FONT_MEDIUM)
        .size(11.5)
        .color(p.text_muted)
        .into()
    };

    let hags_card = info_card(
        p,
        t.hags_title,
        t.hags_desc,
        row![
            text(format!(
                "{}: {}",
                t.hags,
                if app.hw.gpu_scheduling { t.yes } else { t.no }
            ))
            .font(FONT_REGULAR)
            .size(12)
            .color(p.text_secondary),
            Space::new().width(Length::Fill),
            hags_control,
        ]
        .spacing(12)
        .align_y(Vertical::Center)
        .into(),
    );

    // ---- Game boost card ------------------------------------------------
    let mut game_rows = column![].spacing(4).width(Length::Fill);
    if app.game_candidates.is_empty() {
        game_rows = game_rows.push(
            text(if app.game_scanning {
                t.game_scan
            } else {
                t.game_empty
            })
            .font(FONT_REGULAR)
            .size(11.5)
            .color(p.text_muted),
        );
    } else {
        for cand in &app.game_candidates {
            let selected = Some(cand.pid) == app.game_selected;
            let fg = if selected {
                p.text_primary
            } else {
                p.text_secondary
            };
            let mut content = row![
                icons::gamepad(13.0, if selected { p.accent } else { p.text_muted }),
                text(&cand.name).font(FONT_MEDIUM).size(12).color(fg),
                Space::new().width(Length::Fill),
                text(format!("PID {}", cand.pid))
                    .font(FONT_REGULAR)
                    .size(10.5)
                    .color(p.text_muted),
            ]
            .spacing(8)
            .align_y(Vertical::Center);
            if selected {
                content = content.push(icons::check(11.0, p.accent));
            }
            game_rows = game_rows.push(
                button(content)
                    .padding([6, 9])
                    .width(Length::Fill)
                    .style(theme::btn_segment(p, selected))
                    .on_press(Message::SelectGameProcess(cand.pid)),
            );
        }
    }

    let boost_button = primary_button(
        p,
        if app.game_boosting {
            t.game_boosting.into()
        } else {
            t.game_boost.into()
        },
        if app.game_boosting {
            Some(motion::spinner(
                app.motion.spinner_phase,
                13.0,
                p.text_muted,
                p.hairline,
            ))
        } else {
            None
        },
        if app.game_boosting || app.game_candidates.is_empty() {
            None
        } else {
            Some(Message::BoostGame)
        },
    );
    let game_scan_button = secondary_button(
        p,
        t.game_scan.into(),
        None,
        Some(Message::ScanGameProcesses),
    );

    let mut game_col = column![
        row![
            icons::gamepad(16.0, p.accent),
            text(t.game_title)
                .font(FONT_SEMIBOLD)
                .size(13.5)
                .color(p.text_primary),
            Space::new().width(Length::Fill),
            game_scan_button,
        ]
        .spacing(8)
        .align_y(Vertical::Center),
        text(t.game_desc)
            .font(FONT_REGULAR)
            .size(12)
            .color(p.text_secondary),
        game_rows,
    ]
    .spacing(10);

    let mut game_footer = row![boost_button].spacing(8).align_y(Vertical::Center);
    if !app.game_actions.is_empty() {
        game_footer = game_footer.push(secondary_button(
            p,
            t.game_restore.into(),
            None,
            Some(Message::RestoreGameBoost),
        ));
    }
    game_col = game_col.push(game_footer);

    if !app.game_actions.is_empty() {
        game_col = game_col.push(
            row![
                icons::check(12.5, p.success),
                text(format!("{} {}", app.game_actions.len(), t.game_applied))
                    .font(FONT_REGULAR)
                    .size(11.5)
                    .color(p.success),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        );
    }

    let game_card = container(game_col)
        .width(Length::Fill)
        .padding([15, 17])
        .style(theme::surface_panel_style(p));

    // ---- Overclock note --------------------------------------------------
    let oc_card = container(
        column![
            row![
                icons::info(15.0, p.warning),
                text(t.oc_title)
                    .font(FONT_SEMIBOLD)
                    .size(12.5)
                    .color(p.text_primary),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            text(t.oc_desc)
                .font(FONT_REGULAR)
                .size(11.5)
                .color(p.text_secondary),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([14, 16])
    .style(theme::well_style(p));

    let body = column![
        specs_strip,
        intro,
        section_label(p, t.ram),
        ram_card,
        section_label(p, t.perf_title),
        perf_card,
        game_card,
        hags_card,
        oc_card,
    ]
    .spacing(12)
    .padding(Padding {
        top: 14.0 + app.motion.tab_offset_y(),
        right: 20.0,
        bottom: 24.0,
        left: 20.0,
    });

    let scroll = scrollable(body)
        .height(Length::Fill)
        .style(theme::scrollable_style(p));

    column![header, h_divider(p), scroll]
        .height(Length::Fill)
        .into()
}
