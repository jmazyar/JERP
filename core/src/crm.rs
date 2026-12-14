//! CRM and customer service: workflows, analytics and data-file migration.
//!
//! The flow follows Salesforce's model and continues into the ERP:
//!
//! ```text
//! Campaign → Lead ──convert──▶ Account (customer) + Contact + Opportunity
//!                                     │
//!                       Create quote ─┘──▶ Sales order (quotation)
//!                                              │ Confirm  → opportunity Closed won
//!                                              ▼
//!                                   Delivery → Invoice → Payment
//! ```
//!
//! Activities (calls, e-mails, meetings, to-dos, notes) attach to any CRM
//! record and roll up to the account, so every account has one timeline.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{Ctx, Database, Outcome, SCHEMA_VERSION};
use crate::model::*;
use crate::records::Hooks;
use crate::schema::humanize;
use crate::util::*;
use crate::money::SumExact;

/// One month of the sales forecast, split into Salesforce forecast categories.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForecastRow {
    pub period: String,
    pub closed: f64,
    pub commit: f64,
    pub best_case: f64,
    pub pipeline: f64,
    pub weighted: f64,
}

/// Headline CRM and service figures.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrmStats {
    pub open_pipeline: f64,
    pub weighted_pipeline: f64,
    pub open_opportunities: usize,
    pub won_ytd: f64,
    pub won_count_ytd: usize,
    pub lost_count_ytd: usize,
    /// Won ÷ (won + lost) this year, in percent.
    pub win_rate: f64,
    pub avg_deal: f64,
    pub open_leads: usize,
    /// Converted ÷ all leads, in percent.
    pub lead_conversion: f64,
    pub open_cases: usize,
    pub overdue_cases: usize,
    pub urgent_cases: usize,
    pub avg_resolution_days: f64,
    /// Resolved cases closed within their deadline, in percent.
    pub sla_met: f64,
    pub activities_today: usize,
    pub activities_overdue: usize,
}

/// Pipeline and results per opportunity owner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnerRow {
    pub owner: String,
    pub open_deals: usize,
    pub open: f64,
    pub weighted: f64,
    pub won_ytd: f64,
    pub win_rate: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CampaignResult {
    pub leads: usize,
    pub converted: usize,
    pub opportunities: usize,
    pub pipeline: f64,
    pub won: f64,
    /// Return on investment in percent; `None` without costs.
    pub roi: Option<f64>,
}

fn pct(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        (part / whole * 1000.0).round() / 10.0
    } else {
        0.0
    }
}

impl Database {
    // ───────────────────────── housekeeping ─────────────────────────

    /// Rules that need the acting user or today's date after a save.
    pub(crate) fn after_save(&mut self, ctx: &Ctx, kind: EntityKind, id: crate::model::Id) {
        let me = self.user_by_name(&ctx.user).map(|u| u.id);
        let today = ctx.today.clone();
        macro_rules! owner {
            ($t:ty) => {
                if let Some(r) = self.get_mut::<$t>(id) {
                    if r.owner_id.is_none() {
                        r.owner_id = me;
                    }
                }
            };
        }
        match kind {
            EntityKind::Customer => owner!(Customer),
            EntityKind::Contact => owner!(Contact),
            EntityKind::Lead => owner!(Lead),
            EntityKind::Opportunity => owner!(Opportunity),
            EntityKind::Activity => owner!(Activity),
            EntityKind::Campaign => owner!(Campaign),
            EntityKind::Case => {
                owner!(Case);
                if let Some(c) = self.get_mut::<Case>(id) {
                    if !c.is_open() && c.resolved_on.is_empty() {
                        c.resolved_on = today;
                    }
                }
            }
            _ => {}
        }
    }

    /// Remove the activities of a deleted record.
    pub(crate) fn drop_activities(&mut self, kind: EntityKind, id: crate::model::Id) {
        let s = Some(id);
        match kind {
            EntityKind::Lead => self.activities.retain(|a| a.lead_id != s),
            EntityKind::Contact => self.activities.retain(|a| a.contact_id != s),
            EntityKind::Opportunity => self.activities.retain(|a| a.opportunity_id != s),
            EntityKind::Case => self.activities.retain(|a| a.case_id != s),
            EntityKind::Customer => self.activities.retain(|a| a.customer_id != s),
            _ => {}
        }
    }

    // ───────────────────────── workflows ─────────────────────────

    /// Turn a lead into an account, a contact and an opportunity.
    pub(crate) fn convert_lead(&mut self, ctx: &Ctx, id: crate::model::Id) -> Result<Outcome, String> {
        let lead = self.get::<Lead>(id).cloned().ok_or("Lead not found")?;
        match lead.status {
            LeadStatus::Converted => return Err("This lead has already been converted".into()),
            LeadStatus::Unqualified => {
                return Err("Unqualified leads cannot be converted. Change the status first.".into())
            }
            _ => {}
        }
        let name = lead.full_name();
        let account = if lead.company.trim().is_empty() { name.clone() } else { lead.company.trim().to_string() };
        if account.is_empty() {
            return Err("Enter a company or a name first".into());
        }
        let owner = lead.owner_id.or_else(|| self.user_by_name(&ctx.user).map(|u| u.id));

        // 1. account: reuse an existing customer with the same name
        let existing = self.customers.iter().find(|c| c.name.eq_ignore_ascii_case(&account)).map(|c| c.id);
        let customer_id = match existing {
            Some(c) => c,
            None => self.insert(Customer {
                name: account.clone(),
                contact_person: name.clone(),
                email: lead.email.clone(),
                phone: lead.phone.clone(),
                city: lead.city.clone(),
                country: lead.country.clone(),
                website: lead.website.clone(),
                industry: lead.industry.clone(),
                owner_id: owner,
                notes: format!("Converted from lead {} on {}", lead.title(), ctx.today),
                ..Default::default()
            })?,
        };

        // 2. contact: reuse by e-mail, otherwise create (needs a last name)
        let email = lead.email.trim().to_lowercase();
        let by_email = if email.is_empty() {
            None
        } else {
            self.contacts.iter().find(|c| c.email.trim().to_lowercase() == email).map(|c| (c.id, c.customer_id))
        };
        let contact_id = match by_email {
            Some((cid, Some(acc))) if acc == customer_id => Some(cid),
            Some((cid, None)) => {
                if let Some(c) = self.get_mut::<Contact>(cid) {
                    c.customer_id = Some(customer_id);
                }
                Some(cid)
            }
            Some(_) => None, // the address belongs to someone at another account
            None if !lead.last_name.trim().is_empty() => {
                let first = !self.contacts.iter().any(|c| c.customer_id == Some(customer_id));
                Some(self.insert(Contact {
                    first_name: lead.first_name.clone(),
                    last_name: lead.last_name.clone(),
                    job_title: lead.job_title.clone(),
                    customer_id: Some(customer_id),
                    email: lead.email.clone(),
                    phone: lead.phone.clone(),
                    primary: first,
                    owner_id: owner,
                    ..Default::default()
                })?)
            }
            None => None,
        };

        // 3. opportunity
        let opp_id = self.insert(Opportunity {
            name: format!("{account} — new business"),
            customer_id: Some(customer_id),
            contact_id,
            owner_id: owner,
            campaign_id: lead.campaign_id,
            stage: OppStage::Qualification,
            amount: lead.estimated_value,
            close_date: add_days(&ctx.today, 30),
            source: lead.source,
            description: lead.description.clone(),
            ..Default::default()
        })?;

        // 4. carry the lead's history over
        for a in self.activities.iter_mut().filter(|a| a.lead_id == Some(id)) {
            a.customer_id = a.customer_id.or(Some(customer_id));
            a.contact_id = a.contact_id.or(contact_id);
            a.opportunity_id = a.opportunity_id.or(Some(opp_id));
        }
        if let Some(l) = self.get_mut::<Lead>(id) {
            l.status = LeadStatus::Converted;
            l.converted_on = ctx.today.clone();
            l.customer_id = Some(customer_id);
            l.contact_id = contact_id;
            l.opportunity_id = Some(opp_id);
        }
        let who = if contact_id.is_some() && !name.is_empty() { format!(", contact {name}") } else { String::new() };
        Ok(Outcome::new(
            format!("Lead converted: account {account}{who} and a new opportunity"),
            Some(EntityKind::Opportunity),
            Some(opp_id),
        ))
    }

    /// Create a quotation (sales order) from an opportunity.
    pub(crate) fn quote_opportunity(&mut self, ctx: &Ctx, id: crate::model::Id) -> Result<Outcome, String> {
        let o = self.get::<Opportunity>(id).cloned().ok_or("Opportunity not found")?;
        if o.stage.is_closed() {
            return Err("This opportunity is closed".into());
        }
        if let Some(q) = o.quote_id.and_then(|q| self.get::<SalesOrder>(q)) {
            if q.status != OrderStatus::Cancelled {
                return Err(format!("Quote {} already exists for this opportunity", q.number));
            }
        }
        let lines = if !o.lines.is_empty() {
            o.lines.clone()
        } else if o.amount > 0.0 {
            vec![DocLine {
                product_id: None,
                description: o.name.clone(),
                quantity: 1.0,
                unit_price: o.amount,
                discount_pct: 0.0,
                tax_rate: self.settings.default_tax_rate,
            }]
        } else {
            return Err("Add products or an amount to the opportunity first".into());
        };
        let quote = self.insert(SalesOrder {
            customer_id: o.customer_id,
            date: ctx.today.clone(),
            delivery_date: add_days(&ctx.today, 14),
            warehouse_id: self.warehouses.first().map(|w| w.id),
            lines,
            opportunity_id: Some(id),
            notes: format!("Quote for opportunity {} · {}", o.number, o.name),
            ..Default::default()
        })?;
        let number = self.get::<SalesOrder>(quote).map(|q| q.number.clone()).unwrap_or_default();
        if let Some(op) = self.get_mut::<Opportunity>(id) {
            op.quote_id = Some(quote);
            if op.stage < OppStage::Proposal {
                op.stage = OppStage::Proposal;
                op.probability = op.probability.max(OppStage::Proposal.probability());
            }
        }
        Ok(Outcome::new(format!("Quote {number} created"), Some(EntityKind::SalesOrder), Some(quote)))
    }

    /// When a quote is confirmed its opportunity is won. Returns its name.
    pub(crate) fn win_from_quote(&mut self, ctx: &Ctx, so_id: crate::model::Id) -> Option<String> {
        let oid = self.get::<SalesOrder>(so_id)?.opportunity_id?;
        let o = self.get_mut::<Opportunity>(oid)?;
        if o.stage.is_closed() {
            return None;
        }
        o.stage = OppStage::ClosedWon;
        o.probability = 100.0;
        o.close_date = ctx.today.clone();
        Some(o.name.clone())
    }

    /// Board moves and status buttons for leads, opportunities, cases and activities.
    pub(crate) fn set_crm_stage(
        &mut self,
        ctx: &Ctx,
        kind: EntityKind,
        id: crate::model::Id,
        stage: &str,
    ) -> Result<Outcome, String> {
        let today = ctx.today.clone();
        match kind {
            EntityKind::Lead => {
                let s = LeadStatus::parse(stage).ok_or("Unknown status")?;
                if s == LeadStatus::Converted {
                    return Err("Use Convert to turn a lead into an account and opportunity".into());
                }
                let l = self.get_mut::<Lead>(id).ok_or("Lead not found")?;
                if l.status == LeadStatus::Converted {
                    return Err("This lead has already been converted".into());
                }
                l.status = s;
                let t = l.title();
                Ok(Outcome::new(format!("{t}: {}", humanize(s.as_str()).to_lowercase()), Some(kind), Some(id)))
            }
            EntityKind::Opportunity => {
                let s = OppStage::parse(stage).ok_or("Unknown stage")?;
                let o = self.get_mut::<Opportunity>(id).ok_or("Opportunity not found")?;
                o.stage = s;
                o.probability = s.probability();
                if s.is_closed() {
                    o.close_date = today;
                }
                if s == OppStage::ClosedLost && o.lost_reason.trim().is_empty() {
                    o.lost_reason = "Not specified".into();
                }
                let mut msg = match s {
                    OppStage::ClosedWon => format!("'{}' won 🎉", o.name),
                    OppStage::ClosedLost => format!("'{}' marked as lost", o.name),
                    _ => format!("'{}' moved to {}", o.name, humanize(s.as_str()).to_lowercase()),
                };
                if s == OppStage::ClosedLost {
                    // A lost deal's open quotations are cancelled with it.
                    let mut n = 0;
                    for q in self
                        .sales_orders
                        .iter_mut()
                        .filter(|q| q.opportunity_id == Some(id) && q.status == OrderStatus::Quotation)
                    {
                        q.status = OrderStatus::Cancelled;
                        n += 1;
                    }
                    if n > 0 {
                        msg += &format!(" · {n} open quote(s) cancelled");
                    }
                }
                Ok(Outcome::new(msg, Some(kind), Some(id)))
            }
            EntityKind::Case => {
                let s = CaseStatus::parse(stage).ok_or("Unknown status")?;
                let c = self.get_mut::<Case>(id).ok_or("Case not found")?;
                c.status = s;
                if c.is_open() {
                    c.resolved_on.clear();
                } else if c.resolved_on.is_empty() {
                    c.resolved_on = today;
                }
                Ok(Outcome::new(format!("{} is now {}", c.number, humanize(s.as_str()).to_lowercase()), Some(kind), Some(id)))
            }
            EntityKind::Activity => {
                let s = ActivityStatus::parse(stage).ok_or("Unknown status")?;
                let a = self.get_mut::<Activity>(id).ok_or("Activity not found")?;
                a.status = s;
                let verb = if s == ActivityStatus::Done { "done" } else { "reopened" };
                Ok(Outcome::new(format!("'{}' {verb}", a.subject), Some(kind), Some(id)))
            }
            _ => Err("This record has no stages".into()),
        }
    }

    // ───────────────────────── analytics ─────────────────────────

    /// 0–100: how promising a lead is (rating, source, completeness, value, engagement).
    pub fn lead_score(&self, lead: &Lead) -> u32 {
        match lead.status {
            LeadStatus::Converted => return 100,
            LeadStatus::Unqualified => return 0,
            _ => {}
        }
        let mut s = match lead.rating {
            Rating::Hot => 30,
            Rating::Warm => 15,
            Rating::Cold => 0,
        };
        s += match lead.source {
            LeadSource::Referral => 20,
            LeadSource::Partner | LeadSource::Event => 15,
            LeadSource::Campaign | LeadSource::Website => 10,
            LeadSource::ColdCall => 5,
            LeadSource::Other => 0,
        };
        for (filled, pts) in [
            (!lead.email.trim().is_empty(), 10),
            (!lead.phone.trim().is_empty(), 10),
            (!lead.job_title.trim().is_empty(), 5),
            (!lead.company.trim().is_empty(), 5),
        ] {
            if filled {
                s += pts;
            }
        }
        s += match lead.estimated_value {
            v if v >= 100_000.0 => 15,
            v if v >= 25_000.0 => 10,
            v if v > 0.0 => 5,
            _ => 0,
        };
        let touches = self.activities.iter().filter(|a| a.lead_id == Some(lead.id)).count() as u32;
        s += (touches * 5).min(15);
        s.min(100)
    }

    /// Amount and number of opportunities in each stage.
    pub fn pipeline_by_stage(&self) -> Vec<(String, f64, usize)> {
        OppStage::ALL
            .iter()
            .map(|s| {
                let opps: Vec<&Opportunity> = self.opportunities.iter().filter(|o| o.stage.as_str() == *s).collect();
                (s.to_string(), round2(opps.iter().map(|o| o.amount).sum_exact()), opps.len())
            })
            .collect()
    }

    /// Forecast by close month, starting with the current month. Open deals
    /// whose close date has passed count in the current month.
    pub fn forecast(&self, today: &str, months: i32) -> Vec<ForecastRow> {
        let first = month_start(today);
        let mut rows: Vec<ForecastRow> = (0..months.max(1))
            .map(|i| ForecastRow { period: period_of(&add_months(&first, i)), ..Default::default() })
            .collect();
        let first_period = rows[0].period.clone();
        for o in &self.opportunities {
            if o.close_date.is_empty() || o.stage == OppStage::ClosedLost {
                continue;
            }
            let mut p = period_of(&o.close_date);
            if p < first_period {
                if o.stage.is_closed() {
                    continue; // won in an earlier month
                }
                p = first_period.clone();
            }
            let Some(r) = rows.iter_mut().find(|r| r.period == p) else { continue };
            match o.stage.forecast_category() {
                "Closed" => r.closed += o.amount,
                "Commit" => r.commit += o.amount,
                "Best case" => r.best_case += o.amount,
                _ => r.pipeline += o.amount,
            }
            if !o.stage.is_closed() {
                r.weighted += o.weighted();
            }
        }
        for r in rows.iter_mut() {
            r.closed = round2(r.closed);
            r.commit = round2(r.commit);
            r.best_case = round2(r.best_case);
            r.pipeline = round2(r.pipeline);
            r.weighted = round2(r.weighted);
        }
        rows
    }

    pub fn crm_stats(&self, today: &str) -> CrmStats {
        let ys = year_start(today);
        let open: Vec<&Opportunity> = self.opportunities.iter().filter(|o| !o.stage.is_closed()).collect();
        let this_year = |o: &&Opportunity| o.close_date.as_str() >= ys.as_str() && o.close_date.as_str() <= today;
        let won: Vec<&Opportunity> =
            self.opportunities.iter().filter(|o| o.stage == OppStage::ClosedWon).filter(this_year).collect();
        let lost = self.opportunities.iter().filter(|o| o.stage == OppStage::ClosedLost).filter(this_year).count();
        let won_sum: f64 = won.iter().map(|o| o.amount).sum_exact();
        let converted = self.leads.iter().filter(|l| l.status == LeadStatus::Converted).count();
        let resolved: Vec<&Case> =
            self.cases.iter().filter(|c| !c.is_open() && !c.resolved_on.is_empty() && !c.opened_on.is_empty()).collect();
        let res_days: i64 = resolved.iter().map(|c| days_between(&c.opened_on, &c.resolved_on).max(0)).sum();
        let met = resolved.iter().filter(|c| c.due_date.is_empty() || c.resolved_on <= c.due_date).count();
        let open_acts = self.activities.iter().filter(|a| a.status == ActivityStatus::Open);
        CrmStats {
            open_pipeline: round2(open.iter().map(|o| o.amount).sum_exact()),
            weighted_pipeline: round2(open.iter().map(|o| o.weighted()).sum_exact()),
            open_opportunities: open.len(),
            won_ytd: round2(won_sum),
            won_count_ytd: won.len(),
            lost_count_ytd: lost,
            win_rate: pct(won.len() as f64, (won.len() + lost) as f64),
            avg_deal: if won.is_empty() { 0.0 } else { round2(won_sum / won.len() as f64) },
            open_leads: self
                .leads
                .iter()
                .filter(|l| !matches!(l.status, LeadStatus::Converted | LeadStatus::Unqualified))
                .count(),
            lead_conversion: pct(converted as f64, self.leads.len() as f64),
            open_cases: self.cases.iter().filter(|c| c.is_open()).count(),
            overdue_cases: self.cases.iter().filter(|c| c.is_open() && !c.due_date.is_empty() && c.due_date.as_str() < today).count(),
            urgent_cases: self.cases.iter().filter(|c| c.is_open() && c.priority == Priority::Urgent).count(),
            avg_resolution_days: if resolved.is_empty() {
                0.0
            } else {
                (res_days as f64 / resolved.len() as f64 * 10.0).round() / 10.0
            },
            sla_met: pct(met as f64, resolved.len() as f64),
            activities_today: open_acts.clone().filter(|a| a.date == today).count(),
            activities_overdue: open_acts.filter(|a| !a.date.is_empty() && a.date.as_str() < today).count(),
        }
    }

    pub fn sales_by_owner(&self, today: &str) -> Vec<OwnerRow> {
        let ys = year_start(today);
        let mut owners: Vec<Option<crate::model::Id>> = Vec::new();
        for o in &self.opportunities {
            if !owners.contains(&o.owner_id) {
                owners.push(o.owner_id);
            }
        }
        let mut rows: Vec<OwnerRow> = owners
            .into_iter()
            .map(|owner| {
                let mine: Vec<&Opportunity> = self.opportunities.iter().filter(|o| o.owner_id == owner).collect();
                let open: Vec<&&Opportunity> = mine.iter().filter(|o| !o.stage.is_closed()).collect();
                let in_year = |o: &&&Opportunity| o.close_date.as_str() >= ys.as_str();
                let won: Vec<&&Opportunity> = mine.iter().filter(|o| o.stage == OppStage::ClosedWon).filter(in_year).collect();
                let lost = mine.iter().filter(|o| o.stage == OppStage::ClosedLost).filter(in_year).count();
                OwnerRow {
                    owner: owner
                        .map(|u| self.title_of(EntityKind::User, u))
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| "Unassigned".into()),
                    open_deals: open.len(),
                    open: round2(open.iter().map(|o| o.amount).sum_exact()),
                    weighted: round2(open.iter().map(|o| o.weighted()).sum_exact()),
                    won_ytd: round2(won.iter().map(|o| o.amount).sum_exact()),
                    win_rate: pct(won.len() as f64, (won.len() + lost) as f64),
                }
            })
            .collect();
        rows.sort_by(|a, b| (b.open + b.won_ytd).partial_cmp(&(a.open + a.won_ytd)).unwrap_or(std::cmp::Ordering::Equal));
        rows
    }

    /// `(source, leads, converted)` for every lead source in use.
    pub fn leads_by_source(&self) -> Vec<(String, usize, usize)> {
        LeadSource::ALL
            .iter()
            .map(|s| {
                let all: Vec<&Lead> = self.leads.iter().filter(|l| l.source.as_str() == *s).collect();
                let conv = all.iter().filter(|l| l.status == LeadStatus::Converted).count();
                (s.to_string(), all.len(), conv)
            })
            .filter(|r| r.1 > 0)
            .collect()
    }

    pub fn campaign_results(&self, id: crate::model::Id) -> CampaignResult {
        let s = Some(id);
        let leads: Vec<&Lead> = self.leads.iter().filter(|l| l.campaign_id == s).collect();
        let opps: Vec<&Opportunity> = self.opportunities.iter().filter(|o| o.campaign_id == s).collect();
        let won: f64 = opps.iter().filter(|o| o.stage == OppStage::ClosedWon).map(|o| o.amount).sum_exact();
        let cost = self.get::<Campaign>(id).map(|c| c.actual_cost).unwrap_or(0.0);
        CampaignResult {
            leads: leads.len(),
            converted: leads.iter().filter(|l| l.status == LeadStatus::Converted).count(),
            opportunities: opps.len(),
            pipeline: round2(opps.iter().filter(|o| !o.stage.is_closed()).map(|o| o.amount).sum_exact()),
            won: round2(won),
            roi: (cost > 0.0).then(|| ((won - cost) / cost * 1000.0).round() / 10.0),
        }
    }

    /// Activities of a record: open ones first (soonest first), then history (newest first).
    pub fn timeline(&self, kind: EntityKind, id: crate::model::Id) -> Vec<Activity> {
        let s = Some(id);
        let mut v: Vec<Activity> = self
            .activities
            .iter()
            .filter(|a| match kind {
                EntityKind::Customer => a.customer_id == s,
                EntityKind::Contact => a.contact_id == s,
                EntityKind::Lead => a.lead_id == s,
                EntityKind::Opportunity => a.opportunity_id == s,
                EntityKind::Case => a.case_id == s,
                _ => false,
            })
            .cloned()
            .collect();
        v.sort_by(|a, b| {
            let ka = (a.status == ActivityStatus::Done, a.date.clone(), a.time.clone());
            let kb = (b.status == ActivityStatus::Done, b.date.clone(), b.time.clone());
            match (ka.0, kb.0) {
                (false, false) => ka.cmp(&kb),
                (true, true) => kb.cmp(&ka),
                _ => ka.0.cmp(&kb.0),
            }
        });
        v
    }

    // ───────────────────────── loading & migration ─────────────────────────

    /// Read a data file or backup of any version, upgrading it as needed.
    pub fn from_json(text: &str) -> Result<Database, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("This is not a JERP data file: {e}"))?;
        Database::from_value(v)
    }

    /// Like [`Database::from_json`], from parsed JSON.
    pub fn from_value(mut v: Value) -> Result<Database, String> {
        let version = v.get("schema_version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if version > SCHEMA_VERSION {
            return Err("This file was made by a newer version of JERP. Please update the app.".into());
        }
        if version < 2 {
            migrate_v1_leads(&mut v);
        }
        let mut db: Database = serde_json::from_value(v).map_err(|e| format!("The data file is damaged: {e}"))?;
        if version < 4 {
            db.backfill_candidate_history();
        }
        db.schema_version = SCHEMA_VERSION;
        Ok(db)
    }
}

/// Version 1 leads were a mix of lead and opportunity. Keep the person and
/// company, map the stage to a lead status and keep the rest as description.
fn migrate_v1_leads(v: &mut Value) {
    let Some(leads) = v.get_mut("leads").and_then(|l| l.as_array_mut()) else { return };
    for lead in leads.iter_mut() {
        let Some(o) = lead.as_object_mut() else { continue };
        let take = |o: &mut serde_json::Map<String, Value>, k: &str| -> String {
            o.remove(k).and_then(|x| x.as_str().map(str::to_string)).unwrap_or_default()
        };
        let stage = take(o, "stage");
        let title = take(o, "title");
        let notes = take(o, "notes");
        let contact = take(o, "contact");
        let source = take(o, "source");
        let has_customer = o.get("customer_id").map(|c| !c.is_null()).unwrap_or(false);
        let status = match stage.as_str() {
            "Contacted" => "Working",
            "Qualified" | "Proposal" => "Qualified",
            "Won" if has_customer => "Converted",
            "Won" => "Qualified",
            "Lost" => "Unqualified",
            _ => "New",
        };
        let (first, last) = match contact.trim().rsplit_once(' ') {
            Some((f, l)) => (f.to_string(), l.to_string()),
            None => (String::new(), contact.trim().to_string()),
        };
        let value = o.remove("value").and_then(|x| x.as_f64()).unwrap_or(0.0);
        for k in ["probability", "owner", "expected_close"] {
            o.remove(k);
        }
        let source = if LeadSource::parse(&source).is_some() { source } else { "Other".to_string() };
        let description = [title, notes].into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n");
        o.insert("status".into(), Value::from(status));
        o.insert("source".into(), Value::from(source));
        o.insert("first_name".into(), Value::from(first));
        o.insert("last_name".into(), Value::from(last));
        o.insert("estimated_value".into(), Value::from(value));
        o.insert("description".into(), Value::from(description));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};
    use serde_json::json;

    const NOW: &str = "2026-12-13T10:00:00";

    fn run(db: &mut Database, cmd: Command) -> Result<Outcome, String> {
        db.execute(Envelope { user: "admin".into(), now: NOW.into(), cmd })
    }

    fn save(db: &mut Database, kind: EntityKind, record: Value) -> crate::model::Id {
        run(db, Command::Save { kind, record }).expect("save").id.expect("id")
    }

    #[test]
    fn demo_crm_is_consistent() {
        let db = Database::demo("2026-12-13");
        assert!(db.leads.len() >= 8);
        assert!(db.opportunities.len() >= 8);
        assert!(!db.contacts.is_empty() && !db.cases.is_empty() && !db.activities.is_empty() && !db.campaigns.is_empty());
        for o in &db.opportunities {
            assert!(o.customer_id.is_some(), "opportunity without account: {}", o.name);
        }
        let s = db.crm_stats("2026-12-13");
        assert!(s.open_pipeline > 0.0 && s.weighted_pipeline <= s.open_pipeline);
    }

    #[test]
    fn convert_quote_confirm_wins() {
        let mut db = Database::fresh("2026-12-13");
        let lead = save(
            &mut db,
            EntityKind::Lead,
            json!({"first_name": "Ada", "last_name": "Lovelace", "company": "Engine Works", "email": "ada@engine.example", "estimated_value": 12000.0, "status": "Qualified"}),
        );
        save(&mut db, EntityKind::Activity, json!({"kind": "Call", "subject": "Intro call", "date": "2026-12-12", "lead_id": lead}));
        let out = run(&mut db, Command::ConvertLead { id: lead }).unwrap();
        let opp = out.id.unwrap();
        let l = db.get::<Lead>(lead).unwrap();
        assert_eq!(l.status, LeadStatus::Converted);
        assert_eq!(db.customers.len(), 1);
        assert_eq!(db.contacts.len(), 1);
        assert_eq!(db.customers[0].owner_id, db.user_by_name("admin").map(|u| u.id));
        // the call moved to the account timeline
        assert_eq!(db.timeline(EntityKind::Customer, db.customers[0].id).len(), 1);
        // converted leads are locked
        assert!(run(&mut db, Command::ConvertLead { id: lead }).is_err());

        let q = run(&mut db, Command::QuoteOpportunity { id: opp }).unwrap().id.unwrap();
        assert_eq!(db.get::<Opportunity>(opp).unwrap().stage, OppStage::Proposal);
        assert!(run(&mut db, Command::QuoteOpportunity { id: opp }).is_err(), "only one live quote");
        run(&mut db, Command::ConfirmSalesOrder { id: q }).unwrap();
        let o = db.get::<Opportunity>(opp).unwrap();
        assert_eq!(o.stage, OppStage::ClosedWon);
        assert_eq!(o.probability, 100.0);
        assert_eq!(db.crm_stats("2026-12-13").won_ytd, 12000.0);
    }

    #[test]
    fn opportunity_amount_follows_lines() {
        let mut db = Database::fresh("2026-12-13");
        let c = save(&mut db, EntityKind::Customer, json!({"name": "Acme"}));
        let o = save(
            &mut db,
            EntityKind::Opportunity,
            json!({"name": "Deal", "customer_id": c, "close_date": "2027-01-31",
                   "lines": [{"description": "Consulting", "quantity": 10.0, "unit_price": 150.0, "tax_rate": 19.0}]}),
        );
        let opp = db.get::<Opportunity>(o).unwrap();
        assert_eq!(opp.amount, 1500.0);
        assert_eq!(opp.probability, 10.0);
        assert!(opp.number.starts_with("OPP-"));
    }

    #[test]
    fn case_deadline_and_resolution() {
        let mut db = Database::fresh("2026-12-13");
        let id = save(&mut db, EntityKind::Case, json!({"subject": "Flicker", "priority": "Urgent", "opened_on": "2026-12-13"}));
        assert_eq!(db.get::<Case>(id).unwrap().due_date, "2026-12-14");
        run(&mut db, Command::SetStage { kind: EntityKind::Case, id, stage: "Resolved".into() }).unwrap();
        let c = db.get::<Case>(id).unwrap();
        assert_eq!(c.resolved_on, "2026-12-13");
        assert_eq!(db.crm_stats("2026-12-13").sla_met, 100.0);
    }

    #[test]
    fn duplicate_contacts_are_rejected() {
        let mut db = Database::fresh("2026-12-13");
        save(&mut db, EntityKind::Contact, json!({"last_name": "Smith", "email": "a@b.example"}));
        let dup = run(&mut db, Command::Save { kind: EntityKind::Contact, record: json!({"last_name": "Smyth", "email": "A@b.example"}) });
        assert!(dup.is_err());
    }

    #[test]
    fn forecast_buckets() {
        let mut db = Database::fresh("2026-12-13");
        let c = save(&mut db, EntityKind::Customer, json!({"name": "Acme"}));
        for (stage, amount, close) in [("Negotiation", 100.0, "2026-12-20"), ("Proposal", 50.0, "2027-01-10"), ("Prospecting", 30.0, "2026-11-01")] {
            save(&mut db, EntityKind::Opportunity, json!({"name": stage, "customer_id": c, "stage": stage, "amount": amount, "close_date": close}));
        }
        let f = db.forecast("2026-12-13", 3);
        assert_eq!(f[0].period, "2026-12");
        assert_eq!(f[0].commit, 100.0);
        assert_eq!(f[0].pipeline, 30.0, "slipped deals count in the current month");
        assert_eq!(f[1].best_case, 50.0);
    }

    #[test]
    fn migrates_version_1_leads() {
        let old = json!({
            "schema_version": 1,
            "leads": [{"id": 1, "title": "Retrofit", "company": "Helios", "contact": "Anna Berg", "value": 5000.0,
                       "probability": 40.0, "stage": "Contacted", "owner": "Lukas", "source": "Trade fair"}]
        });
        let db = Database::from_json(&old.to_string()).unwrap();
        assert_eq!(db.schema_version, SCHEMA_VERSION);
        let l = &db.leads[0];
        assert_eq!(l.status, LeadStatus::Working);
        assert_eq!((l.first_name.as_str(), l.last_name.as_str()), ("Anna", "Berg"));
        assert_eq!(l.estimated_value, 5000.0);
        assert_eq!(l.source, LeadSource::Other);
        assert!(l.description.contains("Retrofit"));
        assert!(Database::from_json(r#"{"schema_version": 99}"#).is_err());
    }
}
