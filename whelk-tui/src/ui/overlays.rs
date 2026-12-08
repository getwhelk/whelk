use super::*;

pub(crate) fn draw_palette(frame: &mut Frame, area: Rect, app: &App, palette: &Palette) {
    let ledger = app.ledger;
    let entries = app.palette_entries(&palette.query);
    let mut lines = vec![
        Line::from(vec![
            Span::styled("  \u{203a} ", Style::default().fg(ledger.accent)),
            Span::styled(
                if palette.query.is_empty() {
                    "type to filter chats and commands".to_string()
                } else {
                    palette.query.clone()
                },
                Style::default().fg(if palette.query.is_empty() {
                    ledger.secondary
                } else {
                    ledger.foreground
                }),
            ),
        ]),
        Line::from(""),
    ];
    if entries.is_empty() {
        lines.push(Line::styled(
            "  nothing matches.",
            Style::default().fg(ledger.secondary),
        ));
    }
    for (index, (label, hint, _)) in entries.iter().enumerate() {
        let focused = index == palette.selected;
        let mut spans = vec![
            Span::styled(
                if focused { "\u{258c} " } else { "  " },
                Style::default().fg(ledger.accent),
            ),
            Span::styled(
                label.clone(),
                Style::default().fg(if focused {
                    ledger.foreground
                } else {
                    ledger.secondary
                }),
            ),
        ];
        if !hint.is_empty() {
            spans.push(Span::styled(
                format!("   {hint}"),
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::from(spans));
    }

    let offset = list_scroll_offset(2, 1, palette.selected, area.height);

    frame.render_widget(
        Paragraph::new(lines)
            .block(hairline(
                ledger,
                " Go to \u{00b7} \u{2191}\u{2193} \u{00b7} Enter \u{00b7} Esc ",
            ))
            .wrap(Wrap { trim: true })
            .scroll((offset, 0)),
        area,
    );
}

pub(crate) fn draw_rename(frame: &mut Frame, area: Rect, app: &App, form: &RenameForm) {
    let ledger = app.ledger;
    let lines = vec![
        Line::from(""),
        field_row(
            &ledger,
            format!("{:<7}", "TITLE"),
            form.title.clone(),
            true,
            true,
            String::new(),
        ),
        Line::from(""),
        Line::styled(
            "  Enter saves the title. Esc leaves it as it was.",
            Style::default().fg(ledger.secondary),
        ),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Rename this chat ")),
        area,
    );
}

pub(crate) fn draw_confirm(frame: &mut Frame, area: Rect, app: &App, question: &str) {
    let ledger = app.ledger;
    let lines = vec![
        Line::from(""),
        Line::styled(
            format!("  {question}"),
            Style::default().fg(ledger.foreground),
        ),
        Line::from(""),
        Line::styled(
            "  y does it. Any other key leaves everything as it is.",
            Style::default().fg(ledger.secondary),
        ),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Confirm ")),
        area,
    );
}

const ARM_GRANT_COPY: &str =
    "The workspace grants these tools: read and edit files, run commands, build and test, and search.";

pub(crate) fn draw_partner(frame: &mut Frame, area: Rect, app: &App, form: &PartnerForm) {
    let ledger = app.ledger;
    let mut lines: Vec<Line<'static>> = Vec::new();

    if let Some(grant) = &form.grant {
        lines.push(Line::styled(
            "  The partner app scans this to run inference on your server.",
            Style::default().fg(ledger.foreground),
        ));
        lines.push(Line::from(""));
        for row in qr_lines(grant) {
            lines.push(Line::styled(
                row,
                Style::default().fg(theme::QR_DARK).bg(theme::QR_LIGHT),
            ));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {grant}"),
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
        for line in grant_notes(form.renewable) {
            lines.push(Line::styled(line, Style::default().fg(ledger.foreground)));
        }
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(hairline(ledger, " Partner grant ")),
            area,
        );
        return;
    }

    lines.push(Line::styled(
        format!(
            "  Approve a partner app to run inference on {}.",
            form.server.name
        ),
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::from(""));

    for (label, value, field) in [
        ("PARTNER", &form.partner, PartnerField::Partner),
        ("RATE/MIN", &form.rate, PartnerField::Rate),
        ("EXPIRES h", &form.expires_hours, PartnerField::Expires),
    ] {
        let focused = form.field == field;
        lines.push(field_row(
            &ledger,
            format!("{label:<9} "),
            value.clone(),
            focused,
            focused,
            String::new(),
        ));
    }

    let renewable_focused = form.field == PartnerField::Renewable;
    lines.push(Line::from(vec![
        Span::styled(
            if renewable_focused {
                "\u{258c} "
            } else {
                "  "
            },
            Style::default().fg(ledger.accent),
        ),
        Span::styled(
            if form.renewable {
                "RENEWABLE [x] "
            } else {
                "RENEWABLE [ ] "
            },
            Style::default().fg(ledger.secondary),
        ),
        Span::styled(
            "The partner app can renew this grant before it expires, so it lasts until you revoke it.",
            Style::default().fg(ledger.foreground),
        ),
    ]));

    lines.push(Line::from(""));
    let models_focused = form.field == PartnerField::Models;
    lines.push(Line::styled(
        if models_focused {
            "\u{258c} MODELS  Space toggles"
        } else {
            "  MODELS"
        },
        Style::default().fg(if models_focused {
            ledger.accent
        } else {
            ledger.secondary
        }),
    ));
    if form.loading.is_some() {
        lines.push(Line::styled(
            "  reading the server's models...",
            Style::default().fg(ledger.secondary),
        ));
    } else if form.models.is_empty() {
        lines.push(Line::styled(
            "  the server serves no models.",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        for (index, model) in form.models.iter().enumerate() {
            let picked = form.picked.contains(&index);
            let on_cursor = models_focused && index == form.cursor;
            lines.push(Line::from(vec![
                Span::styled(
                    if on_cursor { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    if picked { "[x] " } else { "[ ] " },
                    Style::default().fg(if picked {
                        ledger.success
                    } else {
                        ledger.secondary
                    }),
                ),
                Span::styled(model.id.clone(), Style::default().fg(ledger.foreground)),
                if model.cloud {
                    Span::styled(
                        " CLOUD ",
                        Style::default().fg(ledger.seal_text).bg(ledger.seal),
                    )
                } else {
                    Span::raw("")
                },
            ]));
        }
    }

    lines.push(Line::from(""));
    if form.minting.is_some() {
        lines.push(Line::styled(
            "  minting...",
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }
    if let Some(problem) = &form.problem {
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.failure),
        ));
        lines.push(Line::from(""));
    }
    lines.extend(grant_list_lines(&ledger, form));
    lines.push(Line::styled(
        "  Tab moves, Space toggles, Enter mints, Del revokes a grant, Esc leaves.",
        Style::default().fg(ledger.secondary),
    ));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Approve a partner ")),
        area,
    );
}

pub(crate) fn grant_list_lines(ledger: &theme::Ledger, form: &PartnerForm) -> Vec<Line<'static>> {
    let focused = form.field == PartnerField::Grants;
    let mut lines = vec![Line::styled(
        if focused {
            "\u{258c} RENEWABLE GRANTS"
        } else {
            "  RENEWABLE GRANTS"
        },
        Style::default().fg(if focused {
            ledger.accent
        } else {
            ledger.secondary
        }),
    )];
    if form.grants.is_empty() {
        lines.push(Line::styled(
            "  No renewable grant is live on this server.",
            Style::default().fg(ledger.foreground),
        ));
    }
    for (index, grant) in form.grants.iter().enumerate() {
        let on_cursor = focused && index == form.grant_cursor;
        lines.push(Line::from(vec![
            Span::styled(
                if on_cursor { "\u{258c} " } else { "  " },
                Style::default().fg(ledger.accent),
            ),
            Span::styled(
                grant.partner.clone(),
                Style::default().fg(ledger.foreground),
            ),
            Span::styled(
                format!("  {}", grant.allowed_models.join(", ")),
                Style::default().fg(ledger.secondary),
            ),
        ]));
    }
    if let Some(grant) = form.confirm_revoke.and_then(|index| form.grants.get(index)) {
        lines.push(Line::styled(
            format!(
                "  Revoke the grant for {}? The partner app loses access at once and cannot renew. y revokes, any other key keeps it.",
                grant.partner
            ),
            Style::default().fg(ledger.failure),
        ));
    }
    lines.push(Line::from(""));
    lines
}

pub(crate) fn grant_notes(renewable: bool) -> [&'static str; 2] {
    if renewable {
        [
            "  Give it to the partner app once. The app can renew it, so it lasts until you revoke it.",
            "  Revoke it under RENEWABLE GRANTS in Approve a partner. Esc closes.",
        ]
    } else {
        [
            "  Give it to the partner app once. A grant cannot be recalled before it expires.",
            "  To end access sooner, rotate the org sub-key. Esc closes.",
        ]
    }
}

pub(crate) fn draw_correct(frame: &mut Frame, area: Rect, app: &App, form: &CorrectForm) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::styled(
        "  Type the answer as it should have been. It is kept beside the answer it corrects, as a \
         preference pair.",
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::from(""));
    lines.push(field_row(
        &ledger,
        format!("{:<11}", "CORRECTION"),
        form.text.clone(),
        true,
        true,
        String::new(),
    ));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        format!(
            "  Enter records the correction for {}. Esc leaves.",
            form.message_id.0
        ),
        Style::default().fg(ledger.secondary),
    ));
    let _ = &form.conversation;
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Correct the last answer ")),
        area,
    );
}

pub(crate) fn draw_arm(frame: &mut Frame, area: Rect, app: &App, form: &ArmForm) {
    let ledger = app.ledger;
    let at = |field: ArmField| form.field == field;
    let server = form.chosen();
    let mut lines = vec![
        Line::styled(
            "  Add a workspace: choose the server, its harness, the workspace and the model.",
            Style::default().fg(ledger.foreground),
        ),
        Line::from(""),
        field_row(
            &ledger,
            format!("{:<11}", "SERVER"),
            format!("< {} >", server.name),
            at(ArmField::Server),
            false,
            format!(
                "  {} of {} \u{00b7} {}",
                form.server + 1,
                form.servers.len(),
                server.base_url
            ),
        ),
        field_row(
            &ledger,
            format!("{:<11}", "HARNESS"),
            server_kind_word(&server.kind).to_string(),
            false,
            false,
            "  set by the server row".to_string(),
        ),
        field_row(
            &ledger,
            format!("{:<11}", "WORKSPACE"),
            form.workspace.clone(),
            at(ArmField::Workspace),
            at(ArmField::Workspace),
            workspace_hint(form),
        ),
        field_row(
            &ledger,
            format!("{:<11}", "MODEL"),
            form.model.clone(),
            at(ArmField::Model),
            at(ArmField::Model),
            match (form.model.is_empty(), form.offered_models().len()) {
                (true, _) => "  the server's default".to_string(),
                (false, 0) => String::new(),
                (false, count) => format!("  Left and Right choose from {count}"),
            },
        ),
        Line::from(""),
    ];
    if form.rung.is_some() {
        lines.push(Line::styled(
            format!("  {ARM_GRANT_COPY}"),
            ratatui::style::Style::default().fg(ledger.secondary),
        ));
    }
    lines.extend(rung_lines(&ledger, form.rung, at(ArmField::Approval)));
    if let Some(limited) = form
        .rung
        .and(whelk_server_client::managed_policy::autonomy_notice(
            &app.team_policy(),
        ))
    {
        lines.push(Line::styled(
            format!("  {limited}"),
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }
    lines.extend(mcp_pick_lines(&ledger, &form.mcp, at(ArmField::Mcp)));
    if let Some(problem) = &form.problem {
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.failure),
        ));
        lines.push(Line::from(""));
    }
    lines.push(Line::styled(
        "  Tab moves between the fields. Left and Right change a choice, Space adds or removes an \
         MCP server. Enter adds the workspace and saves it on this server. Esc leaves.",
        Style::default().fg(ledger.secondary),
    ));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Add a workspace ")),
        area,
    );
}

pub(crate) fn workspace_hint(form: &ArmForm) -> String {
    if form.workspace_loading.is_some() {
        return "  reading this server's workspaces\u{2026}".to_string();
    }
    let count = form.known_workspaces.len();
    if let Some(source) = form.workspace_source() {
        return format!(
            "  {} \u{00b7} Left and Right choose from {count}",
            workspace_source_word(source)
        );
    }
    if count > 0 {
        return format!("  Left and Right choose from {count}, or type a path");
    }
    if form.workspace.is_empty() {
        return "  e.g. ~/code/whelk".to_string();
    }
    String::new()
}

pub(crate) fn rung_lines(
    ledger: &Ledger,
    rung: Option<usize>,
    focused: bool,
) -> Vec<Line<'static>> {
    let Some(rung) = rung else {
        return Vec::new();
    };
    let wire = whelk_server_client::APPROVAL_RUNGS[rung];
    vec![
        Line::styled("  APPROVAL", Style::default().fg(ledger.secondary)),
        Line::from(vec![
            Span::styled(
                if focused { "\u{258c} " } else { "  " },
                Style::default().fg(ledger.accent),
            ),
            Span::styled("Asks before  ", Style::default().fg(ledger.foreground)),
            Span::styled(
                format!("< {} >", whelk_server_client::approval_rung_title(wire)),
                Style::default().fg(ledger.accent),
            ),
        ]),
        Line::styled(
            format!("  {}", whelk_server_client::approval_rung_meaning(wire)),
            Style::default().fg(ledger.foreground),
        ),
        Line::from(""),
    ]
}

pub(crate) const MCP_PICK_HINT: &str =
    "Each server you turn on adds its tools to this session. None is added unless you turn it on.";

pub(crate) fn mcp_pick_lines(ledger: &Ledger, pick: &McpPick, focused: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if pick.loading.is_some() {
        lines.push(Line::styled(
            "  Reading this server's MCP servers\u{2026}",
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
        return lines;
    }
    if let Some(problem) = &pick.problem {
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.failure),
        ));
        lines.push(Line::from(""));
        return lines;
    }
    if pick.servers.is_empty() {
        return lines;
    }
    lines.push(Line::styled(
        "  MCP SERVERS",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::styled(
        format!("  {MCP_PICK_HINT}"),
        Style::default().fg(ledger.foreground),
    ));
    for (index, server) in pick.servers.iter().enumerate() {
        let mark = if pick.picked.contains(&server.name) {
            "[x]"
        } else {
            "[ ]"
        };
        let cursor = if focused && index == pick.cursor {
            ">"
        } else {
            " "
        };
        let mut spans = vec![
            Span::styled(format!("  {cursor} "), Style::default().fg(ledger.accent)),
            Span::styled(
                format!("{mark} {}", server.name),
                Style::default().fg(if server.healthy {
                    ledger.foreground
                } else {
                    ledger.secondary
                }),
            ),
        ];
        if !server.healthy {
            spans.push(Span::styled(
                "  not ready on the server",
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::from(spans));
    }
    if let Some(problem) = pick
        .servers
        .get(pick.cursor)
        .and_then(|server| server.problem.as_ref())
    {
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.secondary),
        ));
    }
    lines.push(Line::from(""));
    lines
}

pub(crate) fn seat_report_lines(report: &crate::seat::SeatReport) -> Vec<String> {
    if report.has_seat() || report.is_failure() {
        return report.lines.clone();
    }
    vec![
        "You have no seat on a server. Whelk works fully without one. If someone sent you an \
         invite, pair with their Whelk Server first, then join. A seat is free."
            .to_string(),
    ]
}

pub(crate) fn draw_seat(frame: &mut Frame, area: Rect, app: &App, panel: &SeatPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    if let Some(made) = &panel.invite {
        lines.push(Line::styled(
            "  Send this code, link or QR to the person you invite. Anyone who holds it can join \
             your server, so send it only to them.",
            Style::default().fg(ledger.foreground),
        ));
        lines.push(Line::from(""));
        for row in qr_lines(&made.link) {
            lines.push(Line::styled(
                row,
                Style::default().fg(theme::QR_DARK).bg(theme::QR_LIGHT),
            ));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  Invite code  {}", made.code),
            Style::default().fg(ledger.foreground),
        ));
        lines.push(Line::styled(
            format!("  Invite link  {}", made.link),
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Esc closes. Press i for a new invite.",
            Style::default().fg(ledger.secondary),
        ));
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(hairline(ledger, " Invite someone to your server ")),
            area,
        );
        return;
    }

    match &panel.join {
        None => {
            lines.push(Line::from(""));
            for line in seat_report_lines(&panel.report) {
                lines.push(Line::styled(
                    format!("  {line}"),
                    Style::default().fg(if panel.report.is_failure() {
                        ledger.failure
                    } else {
                        ledger.foreground
                    }),
                ));
            }
            if let Some(warning) = &panel.report.warning {
                lines.push(Line::from(""));
                lines.push(Line::styled(
                    format!("  {warning}"),
                    Style::default().fg(ledger.failure),
                ));
            }
            if let Some(caution) = &panel.report.caution {
                lines.push(Line::from(""));
                lines.push(Line::styled(
                    format!("  {caution}"),
                    Style::default().fg(ledger.secondary),
                ));
            }
            if let Some(retention) =
                whelk_server_client::managed_policy::retention_notice(&app.team_policy())
            {
                lines.push(Line::from(""));
                lines.push(Line::styled(
                    format!("  {retention}"),
                    Style::default().fg(ledger.secondary),
                ));
            }
            lines.push(Line::from(""));
            if let Some((notice, failed)) = &panel.notice {
                lines.push(Line::styled(
                    format!("  {notice}"),
                    Style::default().fg(if *failed {
                        ledger.failure
                    } else {
                        ledger.secondary
                    }),
                ));
                lines.push(Line::from(""));
            }
            lines.push(Line::styled(
                if panel.report.has_seat() {
                    "  i invite someone   j join another server   l give up this seat   Esc close"
                } else {
                    "  i invite someone   j join a server   Esc close"
                },
                Style::default().fg(ledger.secondary),
            ));
            lines.push(Line::styled(
                "  Your seat is checked on this device. Only your own server renews it, and no Whelk service is asked.",
                Style::default().fg(ledger.secondary),
            ));
        }
        Some(form) => {
            lines.push(Line::styled(
                "  Join a server. Paste a whelk://seat link, or a code and the paired server.",
                Style::default().fg(ledger.foreground),
            ));
            lines.push(Line::from(""));

            let server_value = if form.servers.is_empty() {
                "no paired server. Ctrl-N adds one.".to_string()
            } else {
                let (_, name, base) = &form.servers[form.server.min(form.servers.len() - 1)];
                format!("{name} \u{00b7} {base}")
            };
            let rows = [
                (
                    "INVITE",
                    form.invite.as_str(),
                    "whelk://seat link or code",
                    true,
                ),
                (
                    "YOUR NAME",
                    form.holder.as_str(),
                    "shown to your organization",
                    true,
                ),
                (
                    "SERVER",
                    server_value.as_str(),
                    "\u{25c2} \u{25b8} to choose",
                    false,
                ),
            ];
            for (index, (label, value, hint, editable)) in rows.iter().enumerate() {
                let focused = index == form.field;
                let trailing = if *editable {
                    if value.is_empty() && !focused {
                        format!("  {hint}")
                    } else {
                        String::new()
                    }
                } else if focused {
                    format!("  {hint}")
                } else {
                    String::new()
                };
                lines.push(field_row(
                    &ledger,
                    format!("{label:<10}"),
                    (*value).to_string(),
                    focused,
                    focused && *editable,
                    trailing,
                ));
            }

            lines.push(Line::from(""));
            if let Some((notice, failed)) = &panel.notice {
                lines.push(Line::styled(
                    format!("  {notice}"),
                    Style::default().fg(if *failed {
                        ledger.failure
                    } else {
                        ledger.secondary
                    }),
                ));
                lines.push(Line::from(""));
            }
            if let Some(problem) = &form.problem {
                lines.push(Line::styled(
                    format!("  {problem}"),
                    Style::default().fg(ledger.failure),
                ));
                lines.push(Line::from(""));
            }
            lines.push(Line::styled(
                "  Tab moves, \u{25c2} \u{25b8} choose the server, Enter joins, Esc leaves.",
                Style::default().fg(ledger.secondary),
            ));
            lines.push(Line::styled(
                "  Nothing is sent anywhere but the server you choose.",
                Style::default().fg(ledger.secondary),
            ));
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Server seat ")),
        area,
    );
}

pub(crate) fn draw_devices(frame: &mut Frame, area: Rect, app: &App, panel: &DevicesPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  The devices this server can wake for the session.",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));
    match &panel.result {
        Err(sentence) => lines.push(Line::styled(
            format!("  {sentence}"),
            Style::default().fg(ledger.failure),
        )),
        Ok(devices) if devices.is_empty() => lines.push(Line::styled(
            "  No device has turned on wake for this server.",
            Style::default().fg(ledger.secondary),
        )),
        Ok(devices) => {
            for device in devices {
                lines.push(Line::styled(
                    format!("  {}", device.kind.label()),
                    Style::default().fg(ledger.foreground),
                ));
                let added = crate::sync_worker::relative_time(device.registered_at);
                let meta = if device.bundle_id.is_empty() {
                    format!("    added {added}")
                } else {
                    format!("    {} · added {added}", device.bundle_id)
                };
                lines.push(Line::styled(meta, Style::default().fg(ledger.secondary)));
            }
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Esc closes.",
        Style::default().fg(ledger.secondary),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Devices ")),
        area,
    );
}

pub(crate) fn draw_skills(frame: &mut Frame, area: Rect, app: &App, panel: &SkillsPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Turn on the skills for this session. Skills apply when the session starts.",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));
    match &panel.result {
        Err(sentence) => lines.push(Line::styled(
            format!("  {sentence}"),
            Style::default().fg(ledger.failure),
        )),
        Ok(skills) if skills.is_empty() => lines.push(Line::styled(
            "  This server offers no skills.",
            Style::default().fg(ledger.secondary),
        )),
        Ok(skills) => {
            for (index, skill) in skills.iter().enumerate() {
                let on = panel.chosen.iter().any(|id| id == &skill.id);
                let mark = if on { "[x]" } else { "[ ]" };
                let caret = if index == panel.cursor { ">" } else { " " };
                lines.push(Line::styled(
                    format!("{caret} {mark} {}", skill.name),
                    Style::default().fg(ledger.foreground),
                ));
                if !skill.description.is_empty() {
                    lines.push(Line::styled(
                        format!("      {}", skill.description),
                        Style::default().fg(ledger.secondary),
                    ));
                }
            }
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Up and Down move. Space turns a skill on or off. Esc closes.",
        Style::default().fg(ledger.secondary),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Skills ")),
        area,
    );
}

pub(crate) fn draw_sync(frame: &mut Frame, area: Rect, app: &App, panel: &SyncPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(""));

    if panel.enabled {
        lines.push(Line::styled(
            "  Sync is on for this device.",
            Style::default().fg(ledger.foreground),
        ));
    } else {
        lines.push(Line::styled(
            "  Sync is off for this device.",
            Style::default().fg(ledger.foreground),
        ));
    }
    lines.push(Line::from(""));

    lines.push(Line::styled(
        "  Sync moves your chat history, settings and presets between your own devices through \
         your server. The key stays on your devices, so your server keeps only ciphertext it \
         cannot read. Server addresses and keys stay on each device.",
        Style::default().fg(ledger.secondary),
    ));
    let has_server = crate::arm::hub(&app.record.store).ok().flatten().is_some();
    if !has_server {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Sync needs a Whelk Server you run. Press Ctrl-N to pair a server, then turn sync \
             on to start a sync circle.",
            Style::default().fg(ledger.secondary),
        ));
    }
    if !panel.enabled && has_server && app.sync_circle_exists() == Some(true) {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Another of your devices already syncs here. Press l to link this device and share \
             its history.",
            Style::default().fg(ledger.foreground),
        ));
    }
    if let Some(device) = &panel.device {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("  THIS DEVICE  ", Style::default().fg(ledger.secondary)),
            Span::styled(short_key(device), Style::default().fg(ledger.foreground)),
        ]));
    }

    if panel.enabled {
        if let Some(status) = app.sync_status() {
            lines.push(Line::from(""));
            let color = match status.phase {
                whelk_core::sync_status::SyncPhase::Offline => ledger.secondary,
                whelk_core::sync_status::SyncPhase::Error => ledger.failure,
                _ => ledger.foreground,
            };
            for sentence in crate::sync_worker::status_sentences(status) {
                lines.push(Line::styled(
                    format!("  {sentence}"),
                    Style::default().fg(color),
                ));
            }
        }
    }

    lines.push(Line::from(""));
    if let Some((notice, failed)) = &panel.notice {
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.secondary
            }),
        ));
        lines.push(Line::from(""));
    }

    let actions = if panel.syncing.is_some() {
        "  Esc closes"
    } else if panel.enabled {
        "  l link a device   s sync now   x pause sync   Esc close"
    } else {
        "  e turn sync on   l link a device   Esc close"
    };
    lines.push(Line::styled(actions, Style::default().fg(ledger.secondary)));
    lines.push(Line::styled(
        "  No Whelk service is ever in the path. Only your server carries the copy.",
        Style::default().fg(ledger.secondary),
    ));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Cross-device sync ")),
        area,
    );
}

const QR_ROWS_LIMIT: usize = 28;

pub(crate) fn link_qr_lines(id: &str) -> Vec<Line<'static>> {
    let Some(code) = whelk_core::qr::qr_modules(id.to_string()) else {
        return Vec::new();
    };
    let quiet = 2usize;
    let width = code.width as usize;
    let side = width + quiet * 2;
    let dark = |x: usize, y: usize| {
        x >= quiet
            && y >= quiet
            && x - quiet < width
            && y - quiet < width
            && code.dark[(y - quiet) * width + (x - quiet)]
    };
    let style = Style::default()
        .fg(crate::theme::LIGHT.foreground)
        .bg(crate::theme::LIGHT.seal_text);
    (0..side)
        .step_by(2)
        .map(|y| {
            let row: String = (0..side)
                .map(|x| match (dark(x, y), dark(x, y + 1)) {
                    (true, true) => '\u{2588}',
                    (true, false) => '\u{2580}',
                    (false, true) => '\u{2584}',
                    (false, false) => ' ',
                })
                .collect();
            Line::from(vec![Span::from("  "), Span::styled(row, style)])
        })
        .collect()
}

pub(crate) fn draw_link_device(frame: &mut Frame, area: Rect, app: &App, form: &LinkForm) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(""));

    match form.role {
        LinkRole::Choosing => {
            lines.push(Line::styled(
                "  Link a second device to this one. One device shows a code, the other enters it.",
                Style::default().fg(ledger.foreground),
            ));
            lines.push(Line::from(""));
            for (index, label) in [
                "Show a code (this device holds the history)",
                "Enter a code (this device joins another)",
            ]
            .iter()
            .enumerate()
            {
                let selected = index == form.choice;
                lines.push(Line::from(vec![
                    Span::styled(
                        if selected { "\u{258c} " } else { "  " },
                        Style::default().fg(ledger.accent),
                    ),
                    Span::styled(
                        (*label).to_string(),
                        Style::default()
                            .fg(ledger.foreground)
                            .add_modifier(if selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                ]));
            }
        }
        LinkRole::Joiner if form.stages.is_none() => {
            lines.push(Line::styled(
                "  Enter the link id the other device shows.",
                Style::default().fg(ledger.foreground),
            ));
            lines.push(Line::styled(
                "  This terminal has no camera, so it cannot scan the QR code. Type or paste the id.",
                Style::default().fg(ledger.secondary),
            ));
            lines.push(Line::from(""));
            lines.push(field_row(
                &ledger,
                "LINK ID   ".to_string(),
                form.typed_id.clone(),
                true,
                true,
                if form.typed_id.is_empty() {
                    "  from the other device".to_string()
                } else {
                    String::new()
                },
            ));
        }
        _ => {
            if let Some(id) = &form.shown_id {
                lines.push(Line::from(vec![
                    Span::styled("  LINK ID   ", Style::default().fg(ledger.secondary)),
                    Span::styled(id.clone(), Style::default().fg(ledger.foreground)),
                ]));
                lines.push(Line::from(""));
                if form.code.is_none() && area.height as usize > QR_ROWS_LIMIT {
                    lines.extend(link_qr_lines(id));
                    lines.push(Line::from(""));
                }
            }
            match &form.code {
                Some(code) => {
                    lines.push(Line::styled(
                        "  Check this code matches on both devices:",
                        Style::default().fg(ledger.foreground),
                    ));
                    lines.push(Line::from(""));
                    lines.push(Line::from(vec![
                        Span::from("  "),
                        Span::styled(
                            spaced_code(code),
                            Style::default()
                                .fg(ledger.accent)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                }
                None if !form.done => {
                    lines.push(Line::styled(
                        "  Waiting for the other device...",
                        Style::default().fg(ledger.secondary),
                    ));
                }
                None => {}
            }
        }
    }

    lines.push(Line::from(""));
    if let Some((notice, failed)) = &form.notice {
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.secondary
            }),
        ));
        lines.push(Line::from(""));
    }

    let footer = if form.done {
        "  Esc closes"
    } else if form.code.is_some() {
        "  Enter confirms the codes match   Esc cancels"
    } else if form.running() {
        "  Esc cancels"
    } else if matches!(form.role, LinkRole::Joiner) {
        "  Type the link id, Enter reaches the other device, Esc cancels"
    } else {
        "  Up and Down choose, Enter starts, Esc cancels"
    };
    lines.push(Line::styled(footer, Style::default().fg(ledger.secondary)));
    lines.push(Line::styled(
        "  The key moves only between your two devices. Your server never sees it.",
        Style::default().fg(ledger.secondary),
    ));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Link a device ")),
        area,
    );
}

pub(crate) fn short_key(key: &str) -> String {
    let head: String = key.chars().take(16).collect();
    if key.chars().count() > 16 {
        format!("{head}\u{2026}")
    } else {
        head
    }
}

pub(crate) fn spaced_code(code: &str) -> String {
    let digits: Vec<String> = code.chars().map(|digit| digit.to_string()).collect();
    let group = |slice: &[String]| slice.join(" ");
    if digits.len() > 3 {
        format!("{}  {}", group(&digits[..3]), group(&digits[3..]))
    } else {
        group(&digits)
    }
}

pub(crate) fn draw_search(frame: &mut Frame, area: Rect, app: &App, search: &Search) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(vec![
        Span::styled("  ", Style::default().fg(ledger.secondary)),
        Span::styled(search.query.clone(), Style::default().fg(ledger.foreground)),
        Span::styled("\u{2588}", Style::default().fg(ledger.accent)),
    ]));
    lines.push(Line::from(""));

    if !whelk_core::search::query_is_long_enough(&search.query) {
        lines.push(Line::styled(
            format!(
                "  type at least {} characters",
                whelk_record::search::MIN_QUERY_CHARS
            ),
            Style::default().fg(ledger.secondary),
        ));
    } else if search.failed {
        lines.push(Line::styled(
            "  the record could not be searched",
            Style::default().fg(ledger.secondary),
        ));
    } else if search.results.hits.is_empty() {
        lines.push(Line::styled(
            "  nothing in the record matches",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        for (index, hit) in search.results.hits.iter().enumerate() {
            let selected = index == search.selected;
            lines.push(Line::from(vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    hit.conversation_title.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(
                    match hit.role {
                        Role::User => "  YOU",
                        Role::Assistant => "  ASSISTANT",
                        _ => "",
                    },
                    Style::default().fg(ledger.secondary),
                ),
            ]));
            lines.push(Line::styled(
                format!("    {}", hit.snippet),
                Style::default().fg(ledger.foreground),
            ));
        }
    }

    if search.results.truncated {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!(
                "  only the {} most recent chats were searched",
                whelk_record::search::MAX_CONVERSATIONS
            ),
            Style::default().fg(ledger.secondary),
        ));
    }

    let offset = list_scroll_offset(2, 2, search.selected, area.height);

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .scroll((offset, 0))
            .block(hairline(ledger, " Search the record ")),
        area,
    );
}

/// Micro-dollars as a price a person reads: whole cents when it is whole
/// cents, four places when a call costs a fraction of one.
pub(crate) fn dollars(micros: u64) -> String {
    if micros.is_multiple_of(10_000) {
        format!("${:.2}", micros as f64 / 1_000_000.0)
    } else {
        format!("${:.4}", micros as f64 / 1_000_000.0)
    }
}

pub(crate) fn draw_connectors(frame: &mut Frame, area: Rect, app: &App, connectors: &Connectors) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    if let Some(limited) =
        whelk_server_client::managed_policy::connectors_notice(&app.team_policy())
    {
        lines.push(Line::styled(
            format!("  {limited}"),
            Style::default().fg(ledger.secondary),
        ));
    }
    if connectors.failed {
        lines.push(Line::styled(
            "  the server's connectors could not be read",
            Style::default().fg(ledger.secondary),
        ));
    } else if !connectors.asked {
        lines.push(Line::styled(
            "  asking the server",
            Style::default().fg(ledger.secondary),
        ));
    } else if connectors.rows.is_empty() {
        lines.push(Line::styled(
            "  this server offers no connectors",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        if connectors.read_only {
            lines.push(Line::styled(
                "  what this server offers · this chat has no workspace",
                Style::default().fg(ledger.secondary),
            ));
        }
        for (index, row) in connectors.rows.iter().enumerate() {
            let selected = index == connectors.selected;
            let mut spans = vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    if row.enabled { "[on ] " } else { "[   ] " },
                    Style::default().fg(if row.enabled {
                        ledger.foreground
                    } else {
                        ledger.secondary
                    }),
                ),
                Span::styled(
                    row.display_name.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ];
            if row.badged {
                spans.push(Span::styled(
                    "  LEAVES YOUR NETWORK",
                    Style::default().fg(ledger.secondary),
                ));
            }
            if !selected {
                if let Some(label) =
                    whelk_core::connector_egress::connector_egress_copy(row.egress.clone())
                        .map(|copy| copy.label)
                {
                    spans.push(Span::styled(
                        format!("  {label}"),
                        Style::default().fg(ledger.secondary),
                    ));
                }
            }
            lines.push(Line::from(spans));
            if selected {
                if let Some(copy) =
                    whelk_core::connector_egress::connector_egress_copy(row.egress.clone())
                {
                    lines.push(Line::styled(
                        format!("        {}. {}", copy.label, copy.sentence),
                        Style::default().fg(ledger.secondary),
                    ));
                }
                lines.push(Line::styled(
                    format!("        {}", whelk_server_client::auth_sentence(&row.auth)),
                    Style::default().fg(ledger.secondary),
                ));
                if let Some(access) = &row.access {
                    lines.push(Line::styled(
                        format!(
                            "        Access: {}. {}",
                            whelk_core::connector_egress::access_label(access),
                            whelk_core::connector_egress::ACCESS_NOTE
                        ),
                        Style::default().fg(ledger.secondary),
                    ));
                }
                if let Some(cost) = row.cost_micros {
                    lines.push(Line::styled(
                        format!("        up to {} a call, paid", dollars(cost)),
                        Style::default().fg(ledger.secondary),
                    ));
                }
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            if connectors.read_only {
                "  Add a workspace from the ^K palette, and each can be turned on for it"
            } else {
                "  The selected connector shows its facts · Enter or Space toggles · a shows the sign-in link · r changes the access"
            },
            Style::default().fg(ledger.secondary),
        ));
        if connectors.unreadable > 0 {
            lines.push(Line::styled(
                format!(
                    "  {} more the server could not describe.",
                    connectors.unreadable
                ),
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::styled(
            "  Enter toggles. Changes apply on the next turn.",
            Style::default().fg(ledger.secondary),
        ));
    }

    if connectors.asked {
        lines.extend(mcp_server_lines(&ledger, connectors));
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Connectors ")),
        area,
    );
}

pub(crate) fn mcp_server_lines(ledger: &Ledger, connectors: &Connectors) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if let Some(problem) = &connectors.mcp_problem {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.secondary),
        ));
        return lines;
    }
    if connectors.mcp.is_empty() {
        return lines;
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  MCP SERVERS",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::styled(
        "  Each server adds its tools to this session. A tool the server marks read only is a free read. Each other tool asks.",
        Style::default().fg(ledger.secondary),
    ));
    for server in &connectors.mcp {
        let mut spans = vec![Span::styled(
            format!(
                "  {} {}",
                if server.healthy { "[on ]" } else { "[off]" },
                server.name
            ),
            Style::default().fg(if server.healthy {
                ledger.foreground
            } else {
                ledger.secondary
            }),
        )];
        if !server.healthy {
            spans.push(Span::styled(
                "  not reachable",
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::from(spans));
        if let Some(problem) = &server.problem {
            lines.push(Line::styled(
                format!("        {problem}"),
                Style::default().fg(ledger.secondary),
            ));
        }
    }
    lines
}

pub(crate) fn draw_presets(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    picker: &Picker<whelk_record::store::Preset>,
) {
    let ledger = app.ledger;
    let rows: Vec<Line> = picker
        .rows
        .iter()
        .enumerate()
        .flat_map(|(index, preset)| {
            let selected = index == picker.selected;
            let mut lines = vec![Line::from(vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    preset.name.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ])];
            if let Some(model) = &preset.model_id {
                lines.push(Line::styled(
                    format!("    {model}"),
                    Style::default().fg(ledger.secondary),
                ));
            }
            lines
        })
        .collect();
    frame.render_widget(
        Paragraph::new(list_or_reason(
            rows,
            picker.failed,
            "the presets could not be read",
            "no presets on this device yet",
            "  Enter starts a chat from the one picked.",
            ledger,
        ))
        .wrap(Wrap { trim: true })
        .block(hairline(ledger, " Presets ")),
        area,
    );
}

pub(crate) fn draw_projects(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    picker: &Picker<whelk_record::store::Project>,
) {
    let ledger = app.ledger;
    if let Some(name) = &picker.naming {
        let lines = vec![
            Line::styled("  New project", Style::default().fg(ledger.foreground)),
            Line::from(""),
            Line::from(vec![
                Span::styled("\u{258c} ", Style::default().fg(ledger.accent)),
                Span::styled("NAME  ", Style::default().fg(ledger.secondary)),
                Span::styled(name.clone(), Style::default().fg(ledger.foreground)),
                Span::styled("\u{2588}", Style::default().fg(ledger.accent)),
            ]),
            Line::from(""),
            Line::styled(
                "  Enter creates it, Esc cancels.",
                Style::default().fg(ledger.secondary),
            ),
        ];
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: true })
                .block(hairline(ledger, " Projects ")),
            area,
        );
        return;
    }
    let rows: Vec<Line> = picker
        .rows
        .iter()
        .enumerate()
        .flat_map(|(index, project)| {
            let selected = index == picker.selected;
            let mut lines = vec![Line::from(vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    project.name.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ])];
            if !project.system_prompt.trim().is_empty() {
                let prompt = project.system_prompt.replace('\n', " ");
                lines.push(Line::styled(
                    format!("    {prompt}"),
                    Style::default().fg(ledger.secondary),
                ));
            }
            let pinned = pinned_count(app, &project.id);
            if pinned > 0 {
                lines.push(Line::styled(
                    format!("    {pinned} pinned files"),
                    Style::default().fg(ledger.secondary),
                ));
            }
            lines
        })
        .collect();
    frame.render_widget(
        Paragraph::new(list_or_reason(
            rows,
            picker.failed,
            "the projects could not be read",
            "no projects on this device yet. n creates one.",
            "  Enter starts a chat in the one picked. n creates a project.",
            ledger,
        ))
        .wrap(Wrap { trim: true })
        .block(hairline(ledger, " Projects ")),
        area,
    );
}

pub(crate) fn list_or_reason<'a>(
    rows: Vec<Line<'a>>,
    failed: bool,
    when_failed: &'a str,
    when_empty: &'a str,
    footer: &'a str,
    ledger: Ledger,
) -> Vec<Line<'a>> {
    if failed {
        return vec![Line::styled(
            format!("  {when_failed}"),
            Style::default().fg(ledger.secondary),
        )];
    }
    if rows.is_empty() {
        return vec![Line::styled(
            format!("  {when_empty}"),
            Style::default().fg(ledger.secondary),
        )];
    }
    let mut lines = rows;
    if !footer.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(footer, Style::default().fg(ledger.secondary)));
    }
    lines
}

pub(crate) fn pinned_count(app: &App, project_id: &str) -> usize {
    app.record
        .store
        .project_files(project_id)
        .map(|files| files.len())
        .unwrap_or(0)
}

pub(crate) fn draw_picker(frame: &mut Frame, area: Rect, app: &App, picker: &Mentions) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    lines.push(Line::from(vec![
        Span::styled("  @", Style::default().fg(ledger.accent)),
        Span::styled(
            picker.target.clone(),
            Style::default().fg(ledger.foreground),
        ),
        Span::styled("\u{2588}", Style::default().fg(ledger.accent)),
    ]));
    lines.push(Line::from(""));

    if picker.asking {
        lines.push(Line::styled(
            "  asking the server",
            Style::default().fg(ledger.secondary),
        ));
    } else if picker.failed {
        lines.push(Line::styled(
            "  the server could not be asked",
            Style::default().fg(ledger.secondary),
        ));
    } else if picker.candidates.is_empty() {
        lines.push(Line::styled(
            "  nothing in the workspace matches",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        for (index, candidate) in picker.candidates.iter().enumerate() {
            let selected = index == picker.selected;
            lines.push(Line::from(vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    candidate.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ]));
        }
    }

    if picker.total as usize > picker.candidates.len() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!(
                "  showing {} of {} matches",
                picker.candidates.len(),
                picker.total
            ),
            Style::default().fg(ledger.secondary),
        ));
    }

    const HEADER_LINES: u16 = 2;
    let inside = area.height.saturating_sub(2);
    let selected_line = HEADER_LINES + picker.selected as u16;
    let offset = selected_line
        .saturating_add(1)
        .saturating_sub(inside.max(1));

    frame.render_widget(
        Paragraph::new(lines)
            .scroll((offset, 0))
            .block(hairline(ledger, " Mention a file  Tab to choose ")),
        area,
    );
}

pub(crate) fn draw_archive(frame: &mut Frame, area: Rect, app: &App, panel: &ArchivePanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    lines.push(Line::styled(
        format!("  {}", whelk_record::archive::FOOTER),
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::from(""));
    if let Some(retention) =
        whelk_server_client::managed_policy::retention_notice(&app.team_policy())
    {
        lines.push(Line::styled(
            format!("  {retention}"),
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }

    match panel.mode {
        ArchiveMode::Menu => {
            for (index, label) in [whelk_record::archive::EXPORT, whelk_record::archive::IMPORT]
                .iter()
                .enumerate()
            {
                let selected = index == panel.menu;
                lines.push(Line::from(vec![
                    Span::styled(
                        if selected { "\u{258c} " } else { "  " },
                        Style::default().fg(ledger.accent),
                    ),
                    Span::styled(
                        (*label).to_string(),
                        Style::default()
                            .fg(ledger.foreground)
                            .add_modifier(if selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                ]));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Up and Down pick, Enter opens it, Esc closes.",
                Style::default().fg(ledger.secondary),
            ));
        }
        ArchiveMode::Export | ArchiveMode::Import => {
            let exporting = panel.mode == ArchiveMode::Export;
            lines.push(Line::styled(
                format!(
                    "  {}",
                    if exporting {
                        whelk_record::archive::EXPORT_WARNING
                    } else {
                        whelk_record::archive::IMPORT_MESSAGE
                    }
                ),
                Style::default().fg(ledger.foreground),
            ));
            lines.push(Line::from(""));

            let mut rows: Vec<(&str, &str, &str, bool)> = vec![
                (
                    "FILE",
                    panel.path.as_str(),
                    "path to a .whelkarchive file",
                    false,
                ),
                (
                    "PASSPHRASE",
                    panel.passphrase.as_str(),
                    "the passphrase for this archive",
                    true,
                ),
            ];
            if exporting {
                rows.push(("AGAIN", panel.again.as_str(), "the same passphrase", true));
            }
            for (index, (label, value, hint, secret)) in rows.iter().enumerate() {
                let focused = index == panel.field;
                let shown = if *secret && !value.is_empty() {
                    "\u{2022}".repeat(value.chars().count())
                } else {
                    (*value).to_string()
                };
                lines.push(field_row(
                    &ledger,
                    format!("{label:<11}"),
                    shown,
                    focused,
                    focused,
                    if value.is_empty() && !focused {
                        format!("  {hint}")
                    } else {
                        String::new()
                    },
                ));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Tab moves, Enter runs it, Esc closes.",
                Style::default().fg(ledger.secondary),
            ));
        }
    }

    if let Some((notice, failed)) = &panel.notice {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.secondary
            }),
        ));
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Your record ")),
        area,
    );
}

pub(crate) fn draw_artifacts(frame: &mut Frame, area: Rect, app: &App, panel: &ArtifactsPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    lines.push(Line::styled(
        "  This client cannot render HTML. It lists each artifact and writes the one you pick to \
         a file, to open in a browser.",
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::styled(
        "  A browser applies none of the blocking the other clients apply, so an artifact can \
         reach the network when you open it.",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));

    if panel.exporting {
        if let Some(entry) = panel.rows.get(panel.selected) {
            lines.push(Line::from(vec![
                Span::styled("  Export  ", Style::default().fg(ledger.secondary)),
                Span::styled(entry.title.clone(), Style::default().fg(ledger.foreground)),
            ]));
            lines.push(Line::from(""));
        }
        lines.push(Line::from(vec![
            Span::styled("\u{258c} ", Style::default().fg(ledger.accent)),
            Span::styled("FILE  ", Style::default().fg(ledger.secondary)),
            Span::styled(panel.path.clone(), Style::default().fg(ledger.foreground)),
            Span::styled("\u{2588}", Style::default().fg(ledger.accent)),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Enter writes the file, Esc closes.",
            Style::default().fg(ledger.secondary),
        ));
    } else if panel.rows.is_empty() {
        lines.push(Line::styled(
            "  No artifacts yet. When a reply holds an HTML block it appears here.",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        for (index, entry) in panel.rows.iter().enumerate() {
            let selected = index == panel.selected;
            lines.push(Line::from(vec![
                Span::styled(
                    if selected { "\u{258c} " } else { "  " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    entry.title.clone(),
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Up and Down pick, Enter exports the one picked, Esc closes.",
            Style::default().fg(ledger.secondary),
        ));
    }

    if let Some((notice, failed)) = &panel.notice {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.secondary
            }),
        ));
    }

    let inside = area.height.saturating_sub(2);
    let selected_line = 2 + panel.selected as u16;
    let offset = selected_line
        .saturating_add(1)
        .saturating_sub(inside.max(1));
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((if panel.exporting { 0 } else { offset }, 0))
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Artifacts ")),
        area,
    );
}

pub(crate) fn draw_sessions(frame: &mut Frame, area: Rect, app: &App, panel: &SessionsPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    lines.push(Line::styled(
        "  Live sessions on the Whelk Server you run. Pick one to attach this device to it.",
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::styled(
        "  Attaching replays the session here. Your other devices keep their own record.",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));

    if panel.loading.is_some() {
        lines.push(Line::styled(
            "  Reading the server...",
            Style::default().fg(ledger.secondary),
        ));
    } else {
        for (index, row) in panel.rows.iter().enumerate() {
            let selected = index == panel.selected;
            let is_child = row.parent_id.is_some();
            let status = match row.status.as_str() {
                "waiting_for_you" => "waiting for you",
                "working" => "working",
                "done" => "done",
                _ => "idle",
            };
            let shared = if row.shared { "  shared" } else { "" };
            let meta = format!("  {status}  {}  {} turns{shared}", row.model, row.turns);
            let label = if is_child {
                format!("subagent  {}", row.workspace)
            } else {
                row.workspace.clone()
            };
            lines.push(Line::from(vec![
                Span::styled(
                    match (selected, is_child) {
                        (true, _) => "\u{258c} ",
                        (false, true) => "    ",
                        (false, false) => "  ",
                    },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    label,
                    Style::default()
                        .fg(ledger.foreground)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(meta, Style::default().fg(ledger.secondary)),
            ]));
        }
        if !panel.rows.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Up and Down pick, Enter attaches, s shares a read-only link, u stops sharing, Esc closes.",
                Style::default().fg(ledger.secondary),
            ));
        }
    }

    if let Some((notice, failed)) = &panel.notice {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.foreground
            }),
        ));
    }
    if let Some(link) = &panel.link {
        lines.push(Line::styled(
            format!("  {link}"),
            Style::default().fg(ledger.secondary),
        ));
    }

    let inside = area.height.saturating_sub(2);
    let selected_line = 3 + panel.selected as u16;
    let offset = selected_line
        .saturating_add(1)
        .saturating_sub(inside.max(1));
    let block = hairline(ledger, " Sessions on your server ");
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let quiet = panel.loading.is_none()
        && panel.rows.is_empty()
        && !panel.notice.as_ref().is_some_and(|(_, failed)| *failed);
    let rest = if quiet {
        crate::tuck::draw_above(frame, inside, &ledger, lines.len() as u16)
    } else {
        inside
    };
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((offset, 0))
            .wrap(Wrap { trim: true }),
        rest,
    );
}

pub(crate) fn draw_waiting(frame: &mut Frame, area: Rect, app: &App, panel: &WaitingPanel) {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    if !panel.fold.unreadable.is_empty() {
        let count = panel.fold.unreadable.len();
        lines.push(Line::styled(
            if count == 1 {
                "  1 session could not be read. Open it to see why.".to_string()
            } else {
                format!("  {count} sessions could not be read. Open them to see why.")
            },
            Style::default().fg(ledger.failure),
        ));
        lines.push(Line::from(""));
    }
    for (index, item) in panel.fold.items.iter().enumerate() {
        let selected = index == panel.selected;
        lines.push(Line::from(vec![
            Span::styled(
                if selected { "\u{258c} " } else { "  " },
                Style::default().fg(ledger.accent),
            ),
            Span::styled(
                item.session_title.clone(),
                Style::default()
                    .fg(ledger.foreground)
                    .add_modifier(if selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                format!(
                    "    {}  ",
                    whelk_server_client::chat::wait_label(item.label).to_uppercase()
                ),
                Style::default().fg(ledger.secondary),
            ),
            Span::styled(
                item.request.title.clone(),
                Style::default().fg(ledger.foreground),
            ),
        ]));
        if selected {
            let choices = item
                .request
                .options
                .iter()
                .enumerate()
                .map(|(at, option)| format!("{} {}", at + 1, option.label))
                .collect::<Vec<_>>()
                .join("   ");
            lines.push(Line::styled(
                format!("    {choices}"),
                Style::default().fg(ledger.accent),
            ));
        }
    }
    if !panel.fold.items.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Up and Down pick, a number answers, Enter opens the session, Esc closes.",
            Style::default().fg(ledger.secondary),
        ));
    }
    let block = hairline(ledger, " Waiting for you ");
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let rest = if panel.fold.items.is_empty() && panel.fold.unreadable.is_empty() {
        lines.push(Line::styled(
            "  Nothing is waiting. When a session asks for an approval or an answer, it shows up here.",
            Style::default().fg(ledger.foreground),
        ));
        crate::tuck::draw_above(frame, inside, &ledger, lines.len() as u16)
    } else {
        inside
    };
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), rest);
}

const TRUST_MARK: &str = "Private by Whelk";

pub(crate) fn draw_about(frame: &mut Frame, area: Rect, app: &App, scroll: u16) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    lines.push(Line::styled(
        format!(
            "  Whelk terminal client {} \u{00B7} whelk-core {}",
            env!("CARGO_PKG_VERSION"),
            whelk_core::version()
        ),
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::styled(
        format!("  {TRUST_MARK}"),
        Style::default()
            .fg(ledger.foreground)
            .add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        format!("  {}", whelk_core::platform::NOT_ON_THIS_PLATFORM),
        Style::default()
            .fg(ledger.secondary)
            .add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::styled(
        format!("  {}", whelk_core::platform::NOT_ON_THIS_PLATFORM_NOTE),
        Style::default().fg(ledger.secondary),
    ));
    for exclusion in whelk_core::platform::desktop_exclusions()
        .into_iter()
        .chain([whelk_core::platform::TERMINAL_LINKS])
    {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {}", exclusion.title),
            Style::default()
                .fg(ledger.foreground)
                .add_modifier(Modifier::BOLD),
        ));
        lines.push(Line::styled(
            format!("  {}", exclusion.reason),
            Style::default().fg(ledger.secondary),
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Pairing",
        Style::default()
            .fg(ledger.foreground)
            .add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::styled(
        "  This client cannot scan a code. From the command line, `whelk pair accept <code>` writes the servers a code carries into this device's record, and `whelk pair` makes one to share.",
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  KEYS",
        Style::default()
            .fg(ledger.secondary)
            .add_modifier(Modifier::BOLD),
    ));
    for (key, what) in [
        ("Enter", "send the message"),
        (
            "Alt-Enter",
            "a new line in the message (also ^J, and Shift-Enter where the terminal reports it)",
        ),
        ("^A ^E", "the start or the end of the line"),
        ("^U", "delete to the start of the line"),
        ("Arrows", "move in the message"),
        ("Alt-Up", "the chat above; Alt-Down the one below"),
        ("Esc", "stop the running turn, or close a panel"),
        ("Tab", "answer an approval the agent waits on, then 1 to 9"),
        ("PgUp", "scroll the transcript; PgDn back to the end"),
        (
            "^K",
            "the command palette: add a workspace, rewind and export",
        ),
        ("^B", "start a chat"),
        ("^F", "search the record"),
        ("^P", "presets"),
        ("^N", "servers"),
        ("^S", "sessions on the server"),
        (
            "^L",
            "waiting for you: every approval and question, from every session",
        ),
        ("^D", "dictate"),
        ("^T", "your server seat, and invites"),
        ("^O", "attach the file a line names"),
        ("^R", "export or import your record"),
        ("^G", "artifacts"),
        ("^Y", "the changes: stage, commit and open a pull request"),
        ("^W", "this panel"),
        ("^C", "quit"),
    ] {
        lines.push(Line::from(vec![
            Span::styled(format!("  {key:<10}"), Style::default().fg(ledger.accent)),
            Span::styled(what.to_string(), Style::default().fg(ledger.secondary)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled("  /model /effort", Style::default().fg(ledger.accent)),
        Span::styled(
            " set the model and, for a reasoning model, the effort (the terminal has no pill)"
                .to_string(),
            Style::default().fg(ledger.secondary),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("  ^K ^O", Style::default().fg(ledger.accent)),
        Span::styled(
            " add to the session: ^K adds a workspace and connectors, ^O attaches a file (the terminal has no add sheet)"
                .to_string(),
            Style::default().fg(ledger.secondary),
        ),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  LICENSES",
        Style::default()
            .fg(ledger.foreground)
            .add_modifier(Modifier::BOLD),
    ));
    for text in [
        whelk_core::licensing::APP_LICENSE,
        whelk_core::licensing::PLATFORM_LICENSE,
        whelk_core::licensing::COPYRIGHT,
    ] {
        lines.push(Line::styled(
            format!("  {text}"),
            Style::default().fg(ledger.foreground),
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  THIRD-PARTY SOFTWARE",
        Style::default()
            .fg(ledger.foreground)
            .add_modifier(Modifier::BOLD),
    ));
    for line in whelk_core::licensing::NOTICES.lines() {
        lines.push(Line::styled(
            format!("  {line}"),
            Style::default().fg(ledger.foreground),
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Up and Down scroll, Esc closes.",
        Style::default().fg(ledger.secondary),
    ));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .scroll((scroll, 0))
            .block(hairline(ledger, " About and platform ")),
        area,
    );
}

pub(crate) fn draw_council(frame: &mut Frame, area: Rect, app: &App, panel: &CouncilPanel) {
    let ledger = app.ledger;
    let mut lines = vec![Line::styled(
        "  Pick the endpoints to fan the prompt to. Each answers in its own column.",
        Style::default().fg(ledger.foreground),
    )];
    if panel.rows.is_empty() {
        lines.push(Line::styled(
            "  This server has no endpoints to fan to.",
            Style::default().fg(ledger.secondary),
        ));
    }
    for (index, seat) in panel.rows.iter().enumerate() {
        let picked = panel.picked.get(index).copied().unwrap_or(false);
        let is_chair = panel.chairman == Some(index);
        let is_cloud = seat.exposure.eq_ignore_ascii_case("cloud");
        let mut spans = vec![
            Span::styled(
                if index == panel.cursor {
                    "\u{258c} "
                } else {
                    "  "
                },
                Style::default().fg(ledger.accent),
            ),
            Span::styled(
                if picked { "[x] " } else { "[ ] " },
                Style::default().fg(ledger.foreground),
            ),
            Span::styled(seat.server.clone(), Style::default().fg(ledger.foreground)),
        ];
        if !seat.exposure.is_empty() {
            spans.push(Span::styled(
                format!("  {}", seat.exposure.to_uppercase()),
                Style::default().fg(if is_cloud {
                    ledger.work
                } else {
                    ledger.secondary
                }),
            ));
        }
        if is_chair {
            spans.push(Span::styled(
                "  chairman",
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        format!("  Peer review: {}", if panel.review { "on" } else { "off" }),
        Style::default().fg(ledger.secondary),
    ));
    let cloud = panel
        .rows
        .iter()
        .zip(&panel.picked)
        .filter(|(seat, picked)| **picked && seat.exposure.eq_ignore_ascii_case("cloud"))
        .count() as u32;
    let chosen = panel.picked.iter().filter(|flag| **flag).count() as u32;
    let cost =
        whelk_core::spend::council_cost(chosen, cloud, panel.review, panel.chairman.is_some());
    lines.push(Line::styled(
        format!(
            "  {} model calls, {} of {} leaving the perimeter.",
            cost.call_multiplier, cost.cloud_seats, cost.seats
        ),
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Space picks \u{00b7} r review \u{00b7} c chairman \u{00b7} Enter starts \u{00b7} Esc leaves",
        Style::default().fg(ledger.secondary),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Start a council ")),
        area,
    );
}
