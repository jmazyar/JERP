//! Limits on wrong passwords, so that nobody can try them by the thousand.
//!
//! Two counts, each over [`WINDOW`]:
//!
//! * one name from one address ([`PER_ADDRESS`]): stops the usual guessing,
//!   while the person with that name can still sign in from elsewhere;
//! * one name from anywhere ([`PER_NAME`]): stops guessing spread over many
//!   addresses, or with made-up ones.
//!
//! An attempt counts when it starts (many at once do not slip through), and
//! a successful sign-in clears the counts. A third count, wrong passwords
//! from one address whatever the name ([`WRONG_PER_ADDRESS`]), stops one
//! address trying name after name (each check takes a processor for a
//! moment); it counts only wrong passwords, so a whole office behind one
//! address can still sign in, and a sign-in does not clear it. The counts
//! live in memory: a restart forgets them.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use jerp_core::{Command, Module, PortalAction, SupplierAction, User};

const WINDOW: Duration = Duration::from_secs(15 * 60);
const PER_ADDRESS: u32 = 10;
const PER_NAME: u32 = 100;
const WRONG_PER_ADDRESS: u32 = 100;
/// Most names and addresses remembered at a time.
const REMEMBERED: usize = 20_000;

/// A name (`None`: any name), from one address or (`None`) from anywhere.
type Key = (Option<String>, Option<IpAddr>);

/// Count one more in the window of `key`.
fn bump(seen: &mut HashMap<Key, (u32, Instant)>, key: Key) {
    let count = seen.entry(key).or_insert((0, Instant::now()));
    if count.1.elapsed() >= WINDOW {
        *count = (0, Instant::now());
    }
    count.0 += 1;
}

#[derive(Default)]
pub struct Throttle(Mutex<HashMap<Key, (u32, Instant)>>);

impl Throttle {
    fn keys(name: &str, from: IpAddr) -> [(Key, u32); 2] {
        // Like the engine compares names; cut off, as anybody can send any text.
        let name: String = name.trim().to_lowercase().chars().take(100).collect();
        [((Some(name.clone()), Some(from)), PER_ADDRESS), ((Some(name), None), PER_NAME)]
    }

    fn any_name(from: IpAddr) -> Key {
        (None, Some(from))
    }

    /// Count an attempt. `Err`: too many, with the time to wait.
    pub fn attempt(&self, name: &str, from: IpAddr) -> Result<(), Duration> {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= REMEMBERED {
            seen.retain(|_, (_, since)| since.elapsed() < WINDOW);
            if seen.len() >= REMEMBERED {
                // A flood of made-up names: keep the counts that matter.
                seen.retain(|_, (n, _)| *n > 1);
            }
        }
        let keys = Self::keys(name, from);
        let any = Self::any_name(from);
        let limits = keys.iter().map(|(k, most)| (k, *most)).chain([(&any, WRONG_PER_ADDRESS)]);
        for (key, most) in limits {
            if let Some((n, since)) = seen.get(key) {
                if *n >= most && since.elapsed() < WINDOW {
                    return Err(WINDOW.saturating_sub(since.elapsed()));
                }
            }
        }
        for (key, _) in keys {
            bump(&mut seen, key);
        }
        Ok(())
    }

    /// The password was wrong: counts against the address, whatever the name.
    pub fn failed(&self, from: IpAddr) {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bump(&mut seen, Self::any_name(from));
    }

    /// The password was right: forget the attempts.
    pub fn succeeded(&self, name: &str, from: IpAddr) {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for (key, _) in Self::keys(name, from) {
            seen.remove(&key);
        }
    }
}

/// Job applications sent from one address in [`WINDOW`]: applications
/// may carry files, so nobody can fill the server's disk or memory by
/// sending them by the hundred. Generous for an office behind one address.
const APPLICATIONS_PER_ADDRESS: u32 = 30;

/// Job applications lately, per address (counted when they arrive, accepted
/// or not). The counts live in memory: a restart forgets them.
#[derive(Default)]
pub struct Applications(Mutex<HashMap<IpAddr, (u32, Instant)>>);

impl Applications {
    /// Count an application from `from`. `Err`: too many, with the time to wait.
    pub fn attempt(&self, from: IpAddr) -> Result<(), Duration> {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= REMEMBERED {
            seen.retain(|_, (_, since)| since.elapsed() < WINDOW);
        }
        let count = seen.entry(from).or_insert((0, Instant::now()));
        if count.1.elapsed() >= WINDOW {
            *count = (0, Instant::now());
        }
        if count.0 >= APPLICATIONS_PER_ADDRESS {
            return Err(WINDOW.saturating_sub(count.1.elapsed()));
        }
        count.0 += 1;
        Ok(())
    }
}

/// Links to the customer portal (each one an e-mail, or a link that ends
/// the account's earlier ones) one staff member asks for in [`HOUR`]…
const INVITES_PER_STAFF: u32 = 30;
/// …and that go to the accounts of one customer.
const INVITES_PER_CUSTOMER: u32 = 10;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// Who is limited: a staff member, or a customer.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Invited {
    By(u64),
    To(u64),
}

/// Customer portal links lately, per staff member and per customer, so
/// that nobody fills the customers' mailboxes (or the server's e-mail
/// queue) with invitations. The counts live in memory: a restart forgets them.
#[derive(Default)]
pub struct Invitations(Mutex<HashMap<Invited, (u32, Instant)>>);

impl Invitations {
    /// Count a link `staff` asks for an account of `customer`. `Err`: too
    /// many, with what to tell them.
    pub fn attempt(&self, staff: u64, customer: u64) -> Result<(), String> {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= REMEMBERED {
            seen.retain(|_, (_, since)| since.elapsed() < HOUR);
        }
        let minutes = |since: &Instant| HOUR.saturating_sub(since.elapsed()).as_secs() / 60 + 1;
        let limits = [
            (Invited::By(staff), INVITES_PER_STAFF, "You have sent many portal invitations in the last hour"),
            (Invited::To(customer), INVITES_PER_CUSTOMER, "This customer has been sent many portal invitations in the last hour"),
        ];
        for (key, most, why) in limits {
            if let Some((n, since)) = seen.get(&key) {
                if *n >= most && since.elapsed() < HOUR {
                    return Err(format!("{why}. Try again in {} minutes.", minutes(since)));
                }
            }
        }
        for (key, _, _) in limits {
            let count = seen.entry(key).or_insert((0, Instant::now()));
            if count.1.elapsed() >= HOUR {
                *count = (0, Instant::now());
            }
            count.0 += 1;
        }
        Ok(())
    }
}

/// Portal accounts made by inviting a person (the engine's `Invite` of the
/// customer and of the supplier portal), per staff member and per customer,
/// and per staff member and per vendor: the same limits as the links, so
/// that nobody fills the users list (and, with the links that follow, the
/// mailboxes) by the hundred. The engine also caps the accounts of one
/// customer or vendor (`jerp_core::portal::MAX_ACCOUNTS`).
static CUSTOMER_ACCOUNTS: LazyLock<Invitations> = LazyLock::new(Invitations::default);
static SUPPLIER_ACCOUNTS: LazyLock<Invitations> = LazyLock::new(Invitations::default);

/// Count an invitation `cmd` of `staff` makes (other commands pass). `Err`:
/// too many lately, with what to tell the staff member. Only those who may
/// invite are counted: the engine refuses everybody else, who must not use
/// up the invitations of a customer or vendor (and so keep staff from
/// inviting its people).
pub fn account_invitation(staff: &User, cmd: &Command) -> Result<(), String> {
    if staff.role.is_portal() {
        return Ok(());
    }
    match cmd {
        Command::Portal { action: PortalAction::Invite { customer_id, .. } } if staff.role.can(Module::Sales) => {
            CUSTOMER_ACCOUNTS.attempt(staff.id, *customer_id)
        }
        Command::SupplierPortal { action: SupplierAction::Invite { vendor_id, .. } } if staff.role.can(Module::Purchasing) => {
            SUPPLIER_ACCOUNTS.attempt(staff.id, *vendor_id).map_err(|msg| msg.replace("This customer", "This vendor"))
        }
        _ => Ok(()),
    }
}

/// Who is asking. Behind the HTTPS front door (a proxy on a private address)
/// it is the last address in `X-Forwarded-For`, the one the proxy itself saw;
/// from anywhere else that header proves nothing and is ignored.
pub fn client_address(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.ip().to_canonical();
    let private = match peer {
        IpAddr::V4(a) => a.is_private() || a.is_loopback(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local(),
    };
    let forwarded = headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse().ok());
    forwarded.filter(|_| private).unwrap_or(peer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jerp_core::Role;

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([203, 0, 113, n])
    }

    #[test]
    fn guessing_is_stopped_and_others_are_not() {
        let t = Throttle::default();
        for _ in 0..PER_ADDRESS {
            assert!(t.attempt("admin", ip(1)).is_ok());
        }
        assert!(t.attempt(" ADMIN ", ip(1)).is_err(), "the same name, written differently");
        assert!(t.attempt("admin", ip(2)).is_ok(), "from elsewhere");
        assert!(t.attempt("paul", ip(1)).is_ok(), "another name");
        t.succeeded("admin", ip(1));
        assert!(t.attempt("admin", ip(1)).is_ok());
    }

    #[test]
    fn guessing_from_many_addresses_is_stopped() {
        let t = Throttle::default();
        for i in 0..PER_NAME {
            assert!(t.attempt("admin", ip((i / 5) as u8)).is_ok());
        }
        assert!(t.attempt("admin", ip(250)).is_err());
    }

    #[test]
    fn many_names_from_one_address_are_stopped() {
        let t = Throttle::default();
        for i in 0..WRONG_PER_ADDRESS {
            assert!(t.attempt(&format!("name{i}"), ip(1)).is_ok());
            t.failed(ip(1));
        }
        assert!(t.attempt("someone else", ip(1)).is_err(), "one address, name after name");
        assert!(t.attempt("someone else", ip(2)).is_ok(), "other addresses are not affected");
        t.succeeded("someone else", ip(1));
        assert!(t.attempt("admin", ip(1)).is_err(), "a sign-in does not clear the count of wrong passwords");
    }

    #[test]
    fn applications_from_one_address_are_limited() {
        let a = Applications::default();
        for _ in 0..APPLICATIONS_PER_ADDRESS {
            assert!(a.attempt(ip(1)).is_ok());
        }
        assert!(a.attempt(ip(1)).is_err());
        assert!(a.attempt(ip(2)).is_ok(), "other addresses are not affected");
    }

    #[test]
    fn portal_invitations_are_limited_per_staff_member_and_customer() {
        let i = Invitations::default();
        for _ in 0..INVITES_PER_CUSTOMER {
            assert!(i.attempt(1, 7).is_ok());
        }
        let e = i.attempt(2, 7).unwrap_err();
        assert!(e.contains("This customer") && e.contains("minutes"), "{e}");
        // The refused one did not count for the other staff member.
        for n in 0..INVITES_PER_STAFF {
            assert!(i.attempt(2, 100 + u64::from(n)).is_ok());
        }
        let e = i.attempt(2, 999).unwrap_err();
        assert!(e.starts_with("You have sent"), "{e}");
        assert!(i.attempt(3, 999).is_ok(), "others are not affected");
    }

    #[test]
    fn portal_accounts_made_are_limited_too() {
        let invite = |vendor: jerp_core::Id| Command::SupplierPortal { action: SupplierAction::Invite { vendor_id: vendor, name: String::new(), email: String::new() } };
        let staff = |id: jerp_core::Id, role: Role| User { id, role, ..Default::default() };
        // Those who may not invite are refused by the engine, and use up nothing.
        for _ in 0..2 * INVITES_PER_CUSTOMER {
            assert!(account_invitation(&staff(40, Role::Supplier), &invite(9_001)).is_ok());
            assert!(account_invitation(&staff(40, Role::Sales), &invite(9_001)).is_ok());
        }
        for _ in 0..INVITES_PER_CUSTOMER {
            assert!(account_invitation(&staff(41, Role::Purchasing), &invite(9_001)).is_ok());
        }
        let e = account_invitation(&staff(42, Role::Purchasing), &invite(9_001)).unwrap_err();
        assert!(e.starts_with("This vendor"), "{e}");
        assert!(account_invitation(&staff(42, Role::Purchasing), &Command::AutoReconcile).is_ok(), "other commands pass");
    }

    #[test]
    fn forwarded_addresses_count_only_from_a_proxy() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", "198.51.100.9, 203.0.113.7".parse().unwrap());
        assert_eq!(client_address("172.18.0.5:1234".parse().unwrap(), &h), ip(7));
        assert_eq!(client_address("203.0.113.1:1234".parse().unwrap(), &h), ip(1));
        assert_eq!(client_address("172.18.0.5:1234".parse().unwrap(), &HeaderMap::new()), IpAddr::from([172, 18, 0, 5]));
    }
}
