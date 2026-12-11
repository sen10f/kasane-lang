#[derive(Debug, PartialEq)]
pub enum AcctErr {
    Overflow,
    Insufficient,
}

pub struct Account {
    funds: u32,
}

impl Account {
    pub fn new(balance: u32) -> Account {
        Account { funds: balance }
    }

    pub fn balance(&self) -> u32 {
        self.funds
    }

    pub fn deposit(&mut self, amount: u32) -> Result<(), AcctErr> {
        self.funds = self.funds.checked_add(amount).ok_or(AcctErr::Overflow)?;
        Ok(())
    }

    pub fn withdraw(&mut self, amount: u32) -> Result<(), AcctErr> {
        self.funds = self.funds.checked_sub(amount).ok_or(AcctErr::Insufficient)?;
        Ok(())
    }
}
