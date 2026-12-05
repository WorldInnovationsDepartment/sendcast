//! Named sets of accounts. A group is expanded to its accounts when a post is created; later
//! changes to the group never touch existing posts.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::core::accounts;
use crate::error::{Error, ErrorKind, Problem, Result};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// Account ids, in name order.
    pub accounts: Vec<GroupMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub connector: String,
}

fn load(app: &App, id: &str) -> Result<Option<Group>> {
    app.store.read(|c| {
        let Some(name): Option<String> =
            c.query_row("SELECT name FROM groups WHERE id = ?1", [id], |r| r.get(0)).optional()?
        else {
            return Ok(None);
        };
        let mut st = c.prepare(
            "SELECT a.id, a.name, a.connector FROM group_accounts ga JOIN accounts a ON a.id = ga.account_id
             WHERE ga.group_id = ?1 AND a.state != 'disconnected' ORDER BY a.name",
        )?;
        let accounts = st
            .query_map([id], |r| Ok(GroupMember { id: r.get(0)?, name: r.get(1)?, connector: r.get(2)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(Group { id: id.into(), name, accounts }))
    })
}

pub fn unknown_group(name: &str) -> Error {
    Error::not_found("unknown_group", format!("No group is called or has the id '{name}'"))
        .with_hint("List groups with `sendcast list-groups`.")
}

/// Find a group by id or by name (names are matched without regard to case).
pub fn find(app: &App, id_or_name: &str) -> Result<Group> {
    let id: Option<String> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT id FROM groups WHERE id = ?1 OR name = ?1 COLLATE NOCASE LIMIT 1",
            [id_or_name],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    match id {
        Some(id) => load(app, &id)?.ok_or_else(|| unknown_group(id_or_name)),
        None => Err(unknown_group(id_or_name)),
    }
}

pub fn list(app: &App) -> Result<Vec<Group>> {
    let ids: Vec<String> = app.store.read(|c| {
        let mut st = c.prepare("SELECT id FROM groups ORDER BY name COLLATE NOCASE")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    Ok(ids.iter().filter_map(|id| load(app, id).ok().flatten()).collect())
}

fn check_name(app: &App, name: &str, except: Option<&str>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid(vec![Problem::new("missing_input", "A group needs a name").at("name")]));
    }
    if name.chars().count() > 60 {
        return Err(Error::invalid(vec![
            Problem::new("name_too_long", "A group name has at most 60 characters").at("name"),
        ]));
    }
    let clash: Option<(String, String)> = app.store.read(|c| {
        Ok(c.query_row("SELECT id, name FROM groups WHERE name = ?1 COLLATE NOCASE", [name], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
    })?;
    if let Some((id, existing)) = clash
        && Some(id.as_str()) != except
    {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("group_exists", format!("A group called '{existing}' already exists ({id})"))
                .at("name")
                .hint("Choose another name, or add the accounts to the existing group."),
        ));
    }
    Ok(name.to_string())
}

fn check_accounts(app: &App, ids: &[String]) -> Result<()> {
    let mut problems = vec![];
    for (i, id) in ids.iter().enumerate() {
        if accounts::get(app, id).is_err() {
            problems.push(
                Problem::new("unknown_account", format!("No connected account has the id '{id}'"))
                    .at(format!("accounts[{i}]"))
                    .hint("List accounts with `sendcast list-accounts`."),
            );
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(Error::invalid(problems)) }
}

pub fn create(app: &App, name: &str, account_ids: &[String]) -> Result<Group> {
    let name = check_name(app, name, None)?;
    check_accounts(app, account_ids)?;
    let id = crate::new_id("grp");
    let now = app.now();
    app.store.write(|tx| {
        tx.execute("INSERT INTO groups (id, name, created_at) VALUES (?1, ?2, ?3)", params![id, name, now])?;
        for a in account_ids {
            tx.execute(
                "INSERT OR IGNORE INTO group_accounts (group_id, account_id) VALUES (?1, ?2)",
                [&id, a],
            )?;
        }
        Ok(())
    })?;
    find(app, &id)
}

pub fn rename(app: &App, group: &str, new_name: &str) -> Result<Group> {
    let g = find(app, group)?;
    let name = check_name(app, new_name, Some(&g.id))?;
    app.store.write(|tx| {
        tx.execute("UPDATE groups SET name = ?2 WHERE id = ?1", [&g.id, &name])?;
        Ok(())
    })?;
    find(app, &g.id)
}

/// Replace, add or remove members.
pub fn set_members(
    app: &App,
    group: &str,
    add: &[String],
    remove: &[String],
    replace: Option<&[String]>,
) -> Result<Group> {
    let g = find(app, group)?;
    check_accounts(app, add)?;
    if let Some(r) = replace {
        check_accounts(app, r)?;
    }
    app.store.write(|tx| {
        if let Some(r) = replace {
            tx.execute("DELETE FROM group_accounts WHERE group_id = ?1", [&g.id])?;
            for a in r {
                tx.execute(
                    "INSERT OR IGNORE INTO group_accounts (group_id, account_id) VALUES (?1, ?2)",
                    [&g.id, a],
                )?;
            }
        }
        for a in add {
            tx.execute(
                "INSERT OR IGNORE INTO group_accounts (group_id, account_id) VALUES (?1, ?2)",
                [&g.id, a],
            )?;
        }
        for a in remove {
            tx.execute("DELETE FROM group_accounts WHERE group_id = ?1 AND account_id = ?2", [&g.id, a])?;
        }
        Ok(())
    })?;
    find(app, &g.id)
}

/// Delete a group. Its accounts stay connected and no post changes.
pub fn delete(app: &App, group: &str) -> Result<Group> {
    let g = find(app, group)?;
    app.store.write(|tx| {
        tx.execute("DELETE FROM groups WHERE id = ?1", [&g.id])?;
        Ok(())
    })?;
    Ok(g)
}

/// The account ids of a group at this moment; an empty group is an error.
pub fn expand(app: &App, group: &str, path: &str) -> Result<Vec<String>> {
    let g = find(app, group).map_err(|e| e.at(path))?;
    if g.accounts.is_empty() {
        return Err(Error::invalid(vec![
            Problem::new("empty_group", format!("The group '{}' has no accounts", g.name)).at(path).hint(
                format!(
                    "Add accounts with `sendcast update-group --group \"{}\" --add <account-id>`.",
                    g.name
                ),
            ),
        ]));
    }
    Ok(g.accounts.into_iter().map(|a| a.id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{connect_fake, test_app};

    #[tokio::test]
    async fn create_list_and_duplicate_name() {
        let (app, _d) = test_app().await;
        let li = connect_fake(&app, "li").await;
        let x = connect_fake(&app, "x").await;
        let g = create(&app, "Music", &[li.clone(), x.clone()]).unwrap();
        assert_eq!(g.accounts.len(), 2);
        assert_eq!(list(&app).unwrap()[0].name, "Music");
        let e = create(&app, "music", &[]).unwrap_err();
        assert_eq!(e.errors[0].code, "group_exists");
        assert!(e.errors[0].message.contains("'Music'"));
    }

    #[tokio::test]
    async fn account_in_two_groups() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        create(&app, "Personal", std::slice::from_ref(&a)).unwrap();
        create(&app, "Launches", std::slice::from_ref(&a)).unwrap();
        assert_eq!(accounts::get(&app, &a).unwrap().groups, vec!["Launches", "Personal"]);
    }

    #[tokio::test]
    async fn expansion_is_a_snapshot_and_empty_group_fails() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let b = connect_fake(&app, "b").await;
        create(&app, "Personal", std::slice::from_ref(&a)).unwrap();
        let post = crate::testing::schedule_to_group(&app, "Personal", "hi").await;
        set_members(&app, "Personal", std::slice::from_ref(&b), &[], None).unwrap();
        let n: i64 = app
            .store
            .read(|c| {
                Ok(c.query_row("SELECT COUNT(*) FROM targets WHERE post_id = ?1", [&post], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(n, 1, "the group change did not add a target to the existing post");

        create(&app, "Empty", &[]).unwrap();
        let e = expand(&app, "Empty", "groups[0]").unwrap_err();
        assert_eq!(e.errors[0].code, "empty_group");
        assert!(e.errors[0].message.contains("'Empty'"));
    }

    #[tokio::test]
    async fn calendar_filter_by_group() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let b = connect_fake(&app, "b").await;
        create(&app, "Music", std::slice::from_ref(&a)).unwrap();
        let in_music = crate::testing::schedule_simple(&app, &[&a, &b], "both", app.now() + 60).await;
        let other = crate::testing::schedule_simple(&app, &[&b], "only b", app.now() + 60).await;
        let f = crate::core::posts::ListFilter { group: Some("Music".into()), ..Default::default() };
        let ids: Vec<String> =
            crate::core::posts::list(&app, &f).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![in_music]);
        assert!(!ids.contains(&other));
    }

    #[tokio::test]
    async fn delete_keeps_accounts_and_posts() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        create(&app, "Personal", std::slice::from_ref(&a)).unwrap();
        let post = crate::testing::schedule_to_group(&app, "Personal", "hi").await;
        delete(&app, "Personal").unwrap();
        assert!(accounts::get(&app, &a).is_ok());
        let state: String = app
            .store
            .read(|c| Ok(c.query_row("SELECT state FROM targets WHERE post_id = ?1", [&post], |r| r.get(0))?))
            .unwrap();
        assert_eq!(state, "scheduled");
    }
}
