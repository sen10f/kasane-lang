#[derive(Debug, PartialEq)]
pub enum AcctErr { Overflow, Insufficient }
pub struct Account { funds: u32 }
impl Account {
    pub fn new(balance: u32) -> Account
    pub fn balance(&self) -> u32
    pub fn deposit(&mut self, amount: u32) -> Result<(), AcctErr>
    pub fn withdraw(&mut self, amount: u32) -> Result<(), AcctErr>
}
